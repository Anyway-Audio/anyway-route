# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
# Try only: forwards 127.0.0.1:PORT to 127.0.0.2:PORT for the ports given, so that an engine on 127.0.0.2 is
# reached "at 127.0.0.1", where the stand-in page (hostile-server.py, port 8080) can be put in place of its page.
# Usage: python -I hostile-forward.py 65000 65001
import socket, sys, threading, time

def pipe(a, b):
    try:
        while True:
            d = a.recv(65536)
            if not d: break
            b.sendall(d)
    except OSError: pass
    finally:
        for s in (a, b):
            try: s.shutdown(socket.SHUT_RDWR)
            except OSError: pass
            s.close()

def serve(port):
    l = socket.socket(); l.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    l.bind(("127.0.0.1", port)); l.listen(16)
    while True:
        c, _ = l.accept()
        try: u = socket.create_connection(("127.0.0.2", port), timeout=5)
        except OSError: c.close(); continue
        threading.Thread(target=pipe, args=(c, u), daemon=True).start()
        threading.Thread(target=pipe, args=(u, c), daemon=True).start()

for p in sys.argv[1:]:
    threading.Thread(target=serve, args=(int(p),), daemon=True).start()
while True: time.sleep(3600)
