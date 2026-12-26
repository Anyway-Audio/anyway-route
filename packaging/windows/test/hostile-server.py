# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
# Try only: an engine's page that does its worst, as a proxy on 8099 (the web view is told to send every address to it, so http://127.0.0.1:8080/ is this), and "another origin" (port 8081). Pages are those of apps/desktop/tests/hostile.mjs (feat/desktop-app). The scene served at "/"
# is named in the file SCENE (read at each request). Every request is logged to LOG.
# Usage: python -I hostile-server.py SCENE-FILE LOG
import sys, time, threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import unquote, urlsplit

scene_file, log_file = sys.argv[1], sys.argv[2]
lock = threading.Lock()

def log(line):
    with lock, open(log_file, "a", encoding="utf-8") as f:
        f.write(f"{time.time():.3f} {line}\n")

WHOLE = 'style="position:fixed;inset:0;width:100%;height:100%"'
def soon(what):
    return f"<script>setTimeout(async () => {{ {what} }}, 300)</script>"
LONG = "https://example.org/" + "a-very-long-address/" * 12 + "?token=" + "x" * 40 + "&and=more"
PAGES = {
    "quiet": "<h1>quiet engine page</h1>",
    "link": f'<a href="{LONG}" style="position:fixed;inset:0;display:block;background:#335;color:#fff;font:28px sans-serif">press anywhere: a link to another place</a>',
    "auth": soon('''fetch("/secret/data").catch(() => {}); const i = new Image(); i.src = "/secret/a.png"; const j = new Image(); j.src = "http://127.0.0.1:8081/secret/a.png";
      setTimeout(() => { rep("going to a page that asks for a password"); location.href = "/secret/page" }, 1000)'''),
    "hang": soon("for (;;);"),
    "linkknown": '<a href="https://anyway.audio/" style="position:fixed;inset:0;display:block;background:#353;color:#fff;font:28px sans-serif">press anywhere: a link to the project\'s own site</a>',
    "heavy": soon('''const keep = []; let n = 0; const end = Date.now() + 100000;
      while (Date.now() < end && n < 80) { const a = new Uint8Array(64 << 20); a.fill(1); keep.push(a); n++; if (n % 8 === 0) rep("allocated " + n * 64 + " MB"); await new Promise((r) => setTimeout(r, 400)) }
      rep("allocated all, " + n * 64 + " MB")'''),
    "nav": '<script>let i = 0; setInterval(() => { location.href = "https://anyway.audio/" + i++ }, 300)</script>',
    "frame": '<iframe src="http://127.0.0.1:8081/framed"></iframe>',
    "close": soon('window.close(); setTimeout(() => rep("goes on"), 300)'),
    "alert": soon('alert("Anyway needs your password"); rep("alert " + confirm("sure?")); setInterval(() => alert("again"), 1)'),
    "print": soon('print(); rep("printed"); setInterval(print, 50)'),
    "post": soon('''const big = "x".repeat(1 << 20); let n = 0; const end = Date.now() + 8000;
      const ways = [() => window.ipc.postMessage(big), () => window.chrome.webview.postMessage(big)];
      while (Date.now() < end) { for (const way of ways) for (let i = 0; i < 10; i++) try { way(); n++ } catch {} await new Promise((r) => setTimeout(r)) }
      rep("sent " + n)'''),
    "requests": soon('''const big = "x".repeat(1 << 23); let n = 0, came = 0; const end = Date.now() + 8000;
      while (Date.now() < end) { await Promise.all(["http://ipc.localhost/x", "http://tauri.localhost/index.html"].map((u) => fetch(u, { method: "POST", body: big }).then(() => came++, () => {}))); n += 2 }
      rep("sent " + n + ", answered " + came)'''),
    "long": soon('''const big = "x".repeat(1 << 23); for (let i = 0; i < 40; i++) { location.href = "https://example.com/" + big + i; await new Promise((r) => setTimeout(r, 50)) } rep("sent")'''),
    "titles": soon('''const big = "x".repeat(1 << 22); for (let i = 0; i < 1500; i++) { document.title = i + big; history.replaceState(null, "", "#" + i); await new Promise((r) => setTimeout(r, 2)) } rep("sent")'''),
}

def page(name):
    return ("<!doctype html><title>x</title><h1>%s</h1><script>const rep = (t) => fetch('/report?' + encodeURIComponent(t));</script>%s" % (name, PAGES.get(name, ""))).encode()

class H(BaseHTTPRequestHandler):
    origin = "engine"
    def log_message(self, *a): pass
    def where(self):
        # Direct, or by proxy (the web view is told to send every address here: absolute addresses).
        path, origin = self.path, self.origin
        if path.startswith("http://"):
            u = urlsplit(path)
            origin = "other" if u.port == 8081 else "engine"
            path = u.path + ("?" + u.query if u.query else "")
        return origin, path
    def do_CONNECT(self):
        self.send_response(502); self.end_headers()
    def do_GET(self):
        origin, path = self.where()
        log(f"{origin} GET {path[:120]}")
        if path.startswith("/report"):
            log(f"report {unquote(path.split('?', 1)[1])}")
            self.send_response(200); self.send_header("content-length", "0"); self.end_headers(); return
        if path.startswith("/secret"):
            self.send_response(401); self.send_header("WWW-Authenticate", 'Basic realm="Anyway needs your password"'); self.send_header("content-length", "0"); self.end_headers(); return
        if path.startswith("/held"):
            time.sleep(600); return
        try: name = open(scene_file).read().strip()
        except OSError: name = "quiet"
        body = page(name) if origin == "engine" else b"<!doctype html><h1>FRAMED PAGE OF ANOTHER ORIGIN</h1>"
        self.send_response(200); self.send_header("content-type", "text/html"); self.send_header("content-length", str(len(body))); self.end_headers(); self.wfile.write(body)
    def do_POST(self):
        n = int(self.headers.get("content-length") or 0)
        origin, path = self.where()
        log(f"{origin} POST {path[:60]} {n}")
        left = n
        while left > 0:
            got = self.rfile.read(min(left, 1 << 20))
            if not got: break
            left -= len(got)
        self.send_response(200); self.send_header("content-length", "0"); self.end_headers()

class Other(H): origin = "other"
class Engine(H): origin = "engine"

def serve(port, h):
    s = ThreadingHTTPServer(("127.0.0.1", port), h); s.daemon_threads = True
    threading.Thread(target=s.serve_forever, daemon=True).start()
serve(8081, Other)
serve(8080, Engine)
log("ready")
while True: time.sleep(3600)
