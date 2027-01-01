#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
"""Two networks joined by one computer, over a real network stack: two bridges with the same numbers in
both, a PTP leader, a source and a receiver in each, and engines with a port in both.

  scripts/test-join-networks.py [--build] [--bin DIR] [SCENARIO ...]     all without a name; --list

It changes nothing on this machine: it needs Linux, unprivileged user namespaces, ip(8), nsenter(1) and
unshare(1), and no root. PTP is served in those namespaces alone, in domain 42. Every sample is judged
against what its source sent; that it comes in time only where audio threads may have real-time priority.
"""
import argparse
import json
import os
import pathlib
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import threading
import time
import tomllib

ROOT = pathlib.Path(__file__).resolve().parent.parent
TARGET = pathlib.Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
# Arena is home. Theatre has the same numbers, in another subnet.
NETS = {"arena": "192.0.2", "theatre": "198.51.100", "third": "198.51.100"}
NUMBERS = {"clock": 5, "source": 21, "receiver": 31}
SHIFT = 384


def real_time():
    child = "import os; os.sched_setscheduler(0, os.SCHED_FIFO, os.sched_param(10))"
    return subprocess.run([sys.executable, "-c", child], stderr=subprocess.DEVNULL).returncode == 0


TIMED = real_time()
DEADLINE_MS = 2 if TIMED else 60


def run(*args):
    subprocess.run([str(a) for a in args], check=True)


def wire(host, port):
    """The bridge's end of a cable: 15 characters at most."""
    return f"v{port}-{host[:3]}{host.partition('-')[2][:3]}"


def until(what, seconds, ask):
    end = time.time() + seconds
    while time.time() < end:
        if got := ask():
            return got
        time.sleep(0.3)
    raise AssertionError(f"not within {seconds} s: {what}")


class Net:
    def __init__(self):
        self.holds, self.running, self.names = {}, {}, {}
        self.dir = pathlib.Path(tempfile.mkdtemp(prefix="join-"))
        run("ip", "link", "set", "lo", "up")
        for n in NETS:
            run("ip", "link", "add", f"br-{n}", "type", "bridge", "mcast_snooping", "0", "stp_state", "0")
            run("ip", "link", "set", f"br-{n}", "up")
        for n in NETS:
            for what, number in NUMBERS.items():
                self.host(f"{n}-{what}", [(n, number)])
        self.host("one", [("arena", 11), ("theatre", 11)])
        self.host("two", [("arena", 12), ("theatre", 12)])
        # Its home is Theatre.
        self.host("back", [("theatre", 13), ("arena", 13)])
        time.sleep(1)

    def host(self, host, ports):
        # A veth is shown as a network card on a bus where an engine looks for one.
        for i, _ in enumerate(ports):
            card = self.dir / f"{host}.net" / f"eth{i}"
            (card / "device").mkdir(parents=True)
            (card / "device" / "driver").symlink_to("/sys/bus/pci/drivers/lab")
            for name, holds in {"type": "1", "flags": "0x1003", "carrier": "1", "speed": "1000"}.items():
                (card / name).write_text(holds + "\n")
        own = f"mount --bind {self.dir}/{host}.net /sys/class/net && hostname lab-{host} && touch {self.dir}/{host}.up && exec sleep infinity"
        hold = subprocess.Popen(["unshare", "-n", "-m", "-u", "sh", "-c", own])
        self.holds[host], self.names[host] = hold, [f"{NETS[n]}.{number}" for n, number in ports]
        until(f"{host} is there", 10, (self.dir / f"{host}.up").exists)
        self.inside(host, "ip", "link", "set", "lo", "up")
        for i, (n, number) in enumerate(ports):
            run("ip", "link", "add", wire(host, i), "type", "veth", "peer", "name", f"eth{i}", "netns", hold.pid)
            run("ip", "link", "set", wire(host, i), "master", f"br-{n}", "up")
            self.inside(host, "ip", "addr", "add", f"{NETS[n]}.{number}/24", "dev", f"eth{i}")
            self.inside(host, "ip", "link", "set", f"eth{i}", "up")
        self.inside(host, "ip", "route", "add", "224.0.0.0/4", "dev", "eth0")

    def enter(self, host):
        return ["nsenter", "-t", str(self.holds[host].pid), "-n", "-m", "-u"]

    def inside(self, host, *args):
        run(*self.enter(host), *args)

    def start(self, name, host, *args):
        out = open(self.dir / f"{name}.log", "ab")
        self.running[name] = subprocess.Popen(self.enter(host) + [str(a) for a in args], stdout=out, stderr=out)

    def kill(self, name, how=signal.SIGKILL):
        p = self.running.pop(name)
        p.send_signal(how)
        p.wait()

    def cable(self, host, port, up):
        run("ip", "link", "set", wire(host, port), "up" if up else "down")

    def plug(self, host, port, network):
        run("ip", "link", "set", wire(host, port), "master", f"br-{network}")

    def end(self):
        for name in list(self.running):
            self.kill(name)
        for hold in self.holds.values():
            hold.kill()
        shutil.rmtree(self.dir, ignore_errors=True)

    # What the scenarios are made of.

    def network(self, n, priority, first, **more):
        """Its leader, and a source of one stream: 1 in Arena, 2 in Theatre, 3 in the third."""
        self.start(f"{n}-clock", f"{n}-clock", LAB, "clock", "--interface", f"{NETS[n]}.5", "--domain", 42, "--priority", priority)
        args = [a for k, v in more.items() for a in (f"--{k}", v)]
        self.start(f"{n}-source", f"{n}-source", LAB, "source", "--interface", f"{NETS[n]}.21", "--domain", 42, "--first", first, *args)

    def both(self, arena=100, theatre=110, **more):
        self.network("arena", arena, 1, **more)
        self.network("theatre", theatre, 2, **more)

    def engine(self, host):
        self.start(host, host, ENGINE, "run", "--interface", self.names[host][0], "--domain", 42, "--card", "null",
                   "--patch", self.dir / host / "patch.toml", "--no-web")
        until(f"{host} answers", 30, lambda: self.facts(host) is not None)

    def facts(self, host, order=None):
        command = [LAB, "networks", "--to", f"{self.names[host][0]}:65000"]
        if order:
            command += ["--order", json.dumps(order)]
        done = subprocess.run(self.enter(host) + [str(a) for a in command], capture_output=True, text=True)
        if done.returncode:
            assert not order, f"{order}: {done.stderr}"
            return None
        return json.loads(done.stdout) if done.stdout.strip() else {}

    def order(self, host, do, **more):
        facts = self.facts(host, {"do": do, **more})
        assert facts["said"]["ok"], f"{do}: {facts['said']['text']}"
        return facts

    def look(self, host):
        self.order(host, "look", port=self.names[host][1])
        return until("looked", 30, lambda: (f := self.facts(host)) and f["look"] and f["look"]["done"] and f["look"])

    def clock(self, host):
        """The line of the other network, and whether it is bad."""
        facts = self.facts(host)
        if not facts or not facts.get("join"):
            return "", False
        row = facts["join"]["rows"][1]
        return row["text"], row.get("bad", False)

    def leads(self, host, seconds=60):
        return until(f"{host} gives the time", seconds, lambda: (c := self.clock(host))[0] and not c[1] and c[0].startswith("Time of") and c)

    def join(self, host="one", home="Arena", other="Theatre"):
        self.look(host)
        self.order(host, "join", home=home, other=other, ask=False)

    def carry(self, host="one", source="198.51.100.21"):
        """Brings the source's stream over: what the document has of it."""
        find = lambda: [s for s in (self.facts(host) or {}).get("streams", []) if s["from"] == source]
        stream = until("the stream is listed", 45, find)[0]
        self.order(host, "carry", key=stream["key"])
        return self.crossings(host)[-1]

    def crossings(self, host="one"):
        return tomllib.loads((self.dir / host / "networks.toml").read_text())["crossing"]

    def plays(self, host="one", seconds=60):
        is_playing = lambda: (f := self.facts(host)) and f["crossings"] and all("laying" in c["text"] and not (TIMED and c["bad"]) for c in f["crossings"])
        until("it plays", seconds, is_playing)

    def hear(self, n, plans, seconds, doing=lambda: None):
        """What the receiver of a network hears: a plan is (group, ssrc, shift, stream)."""
        plan = self.dir / f"plan-{n}"
        lines = [f"{group} 5004 {ssrc} 2 {shift} {stream}.1 {stream}.2\n" for group, ssrc, shift, stream in plans]
        plan.write_text("".join(lines))
        p = subprocess.Popen(self.enter(f"{n}-receiver") + [LAB, "receive", "--interface", f"{NETS[n]}.31", "--domain", "42",
                             "--plan", str(plan), "--seconds", str(seconds), "--deadline-ms", str(DEADLINE_MS)],
                             stdout=subprocess.PIPE, text=True)
        assert p.stdout.readline().strip() == "ready"
        doing()
        heard = [json.loads(text) for text in p.stdout]
        assert p.wait() == 0
        return heard

    def watch(self, seconds, doing):
        """The sources of both networks as their own receivers hear them, while `doing` happens."""
        heard, threads = {}, []
        for n, stream in (("arena", 1), ("theatre", 2)):
            plans = [(f"239.70.21.{self.named.get(n, stream)}", 0, 0, stream)]
            work = lambda n=n, plans=plans: heard.__setitem__(n, self.hear(n, plans, seconds)[0])
            threads.append(threading.Thread(target=work))
        for t in threads:
            t.start()
        time.sleep(2)
        doing()
        for t in threads:
            t.join()
        assert len(heard) == 2, "a receiver failed"
        for n, line in heard.items():
            whole(n, line, seconds)

    named = {}

    def crossing(self, c, seconds=3, stream=2, doing=lambda: None):
        return self.hear("arena", [(c["group"], c["ssrc"], SHIFT, stream)], seconds, doing)[0]


def whole(what, line, seconds):
    """Every sample right, and none missing."""
    print(f"   {what}: " + json.dumps({k: line[k] for k in ("packets", "missing_ms", "late", "latest_us", "broken", "right", "silent", "other")}))
    spoiled = line["missing_ms"] + line["late"] + line["broken"] + max(line["silent"]) + max(line["other"])
    assert line["packets"] > seconds * 800, f"{what}: {line}"
    assert spoiled <= (0 if TIMED else seconds * 50), f"{what}: {line}"


class Sniff:
    """What a computer sends into a network, seen at the bridge: (protocol, destination, port)."""

    def __init__(self, port, address):
        self.at = socket.socket(socket.AF_PACKET, socket.SOCK_RAW, socket.htons(3))
        self.at.bind((port, 0))
        self.at.settimeout(0.2)
        self.address, self.seen, self.going = socket.inet_aton(address), {}, True
        self.thread = threading.Thread(target=self.work, daemon=True)
        self.thread.start()

    def work(self):
        while self.going:
            try:
                frame = self.at.recv(2048)
            except socket.timeout:
                continue
            if frame[12:14] != b"\x08\x00" or frame[26:30] != self.address:
                continue
            to, protocol = socket.inet_ntoa(frame[30:34]), frame[23]
            at = 14 + (frame[14] & 15) * 4
            port = int.from_bytes(frame[at + 2:at + 4]) if protocol in (6, 17) else 0
            # A multicast DNS message that answers, and does not only ask.
            says = port == 5353 and int.from_bytes(frame[at + 14:at + 16]) > 0
            key = ("IGMP" if protocol == 2 else "answer" if says else port, to)
            self.seen[key] = self.seen.get(key, 0) + 1

    def stop(self):
        self.going = False
        self.thread.join()
        return self.seen


def reaches(net, host, address):
    """Whether the engine at `address` answers an AES70 controller on `host`."""
    command = [LAB, "networks", "--to", f"{address}:65000"]
    return subprocess.run(net.enter(host) + [str(c) for c in command], capture_output=True).returncode == 0


def off(net):
    """Nobody joins anything: no packet goes into the other network, no thread runs, no file is made."""
    net.both()
    sniff = Sniff(wire("one", 1), "198.51.100.11")
    net.engine("one")
    time.sleep(12)
    assert net.facts("one") == {}, "there are facts"
    pid = subprocess.run(net.enter("one") + ["pgrep", "-n", "anyway-route"], capture_output=True, text=True).stdout
    threads = [t.read_text().strip() for t in pathlib.Path(f"/proc/{net.running['one'].pid}/task").glob("*/comm")]
    assert threads and "route-join" not in threads, f"{pid} {threads}"
    assert not (net.dir / "one" / "networks.toml").exists()
    # The ports alone: read, and nothing sent.
    ports = net.order("one", "ports")["ports"]
    assert [p["address"] for p in ports] == ["198.51.100.11"] and not ports[0]["why"], ports
    time.sleep(2)
    seen = {k: n for k, n in sniff.stop().items() if k[0] not in ("IGMP", 5353)}
    assert not seen, f"sent into the other network: {seen}"


def joins(net):
    """Two networks are joined: one time, a stream comes over sample by sample, and nothing else does."""
    net.both()
    net.engine("one")
    sniff = Sniff(wire("one", 1), "198.51.100.11")
    look = net.look("one")
    print("   the look:", json.dumps({k: look[k] for k in ("both", "then", "small", "why")}))
    assert not look["why"] and look["both"][0][1:] == ["192.0.2.0/24", "198.51.100.0/24"], look
    led = [k for k in sniff.stop() if k[0] in (319, 320)]
    assert not led, f"PTP was sent before the join: {led}"

    sniff = Sniff(wire("one", 1), "198.51.100.11")
    net.watch(25, lambda: (net.order("one", "join", home="Arena", other="Theatre", ask=False), print("   the clock:", net.leads("one"))))
    c = net.carry()
    net.plays()
    time.sleep(3)
    net.watch(8, lambda: whole("Theatre's stream in Arena", net.crossing(c, 4), 4))
    assert c["name"] == "Lab Box 02 : 1 (Theatre)" and c["group"].startswith("239.69."), c
    refused = net.facts("one", {"do": "carry", "key": net.facts("one")["crossings"][0]["key"]})["said"]
    assert not refused["ok"], "brought over twice"

    # Its control and its page are not for the other network.
    for host in ("theatre-receiver", "theatre-source"):
        net.inside(host, "ip", "route", "add", "192.0.2.0/24", "via", "198.51.100.11")
        for address in ("198.51.100.11", "192.0.2.11"):
            assert not reaches(net, host, address), f"{host} reaches the control at {address}"
    assert reaches(net, "arena-receiver", "192.0.2.11"), "nobody reaches the control"
    seen = sniff.stop()
    print("   sent into Theatre:", sorted({str(p) for p, _ in seen}))
    other = {k: n for k, n in seen.items() if k[0] not in ("IGMP", 319, 320, 5353, 0)}
    other = {k: n for k, n in other.items() if k[1] not in ("198.51.100.31", "198.51.100.21")}
    assert not other, f"sent into Theatre: {other}"

    # And it ends: withdrawn in Arena, and neither network's own sound is touched.
    net.watch(10, lambda: net.order("one", "end"))
    assert net.crossing(c, 1)["packets"] == 0, "still sent"
    assert net.facts("one").get("join") is None


def better(net):
    """Theatre's clock is the better one: nothing is joined, and it is said what to do."""
    net.both(arena=110, theatre=100)
    net.engine("one")
    look = net.look("one")
    print("  ", look["why"] or look["then"], look["make_primary"])
    assert look["make_primary"], look
    said = net.facts("one", {"do": "join", "home": "Arena", "other": "Theatre", "ask": False})["said"]
    assert not said["ok"], said


def same_numbers(net):
    """A stream of the same name, group and session in both networks: each is heard in its own."""
    net.named = {"arena": 7, "theatre": 7}
    net.both(named=7, session=4711)
    net.engine("one")
    net.join()
    net.leads("one")
    c = net.carry()
    net.plays()
    time.sleep(2)
    assert c["group"] != "239.70.21.7" and c["session_id"] != 4711, c
    net.watch(8, lambda: whole("Theatre's in Arena", net.crossing(c, 4), 4))


def killed(net):
    """SIGKILL for the computer that joins, and its start: each network plays on, and the same stream comes back."""
    net.both()
    net.engine("one")
    net.join()
    net.leads("one")
    c = net.carry()
    net.plays()
    time.sleep(6)
    net.watch(20, lambda: net.kill("one"))
    assert net.crossing(c, 1)["packets"] == 0

    def again():
        began = time.time()
        net.engine("one")
        net.plays()
        print(f"   plays again {time.time() - began:.0f} s after its start")

    net.watch(50, again)
    assert net.crossings() == [c], "another identity"
    whole("Theatre's in Arena", net.crossing(c), 3)


def cable(net):
    """The cable to Theatre is pulled, and put back: silence in Arena, then the same stream."""
    net.both()
    net.engine("one")
    net.join()
    net.leads("one")
    c = net.carry()
    net.plays()
    time.sleep(2)

    def pulled():
        net.cable("one", 1, False)
        until("it is said", 20, lambda: net.clock("one")[1])
        time.sleep(3)
        print("  ", net.clock("one"), net.facts("one")["crossings"][0]["text"])
        silent = net.crossing(c, 1)
        assert max(silent["other"]) == 0 and max(silent["right"]) == 0, f"not silent: {silent}"
        net.cable("one", 1, True)
        net.leads("one")

    net.watch(50, pulled)
    net.plays()
    time.sleep(2)
    whole("Theatre's in Arena", net.crossing(c), 3)


def home_cable(net):
    """The cable to Arena is pulled, and put back: Theatre plays on with one time."""
    net.both()
    net.engine("one")
    net.join()
    net.leads("one")
    c = net.carry()
    net.plays()

    def pulled():
        net.cable("one", 0, False)
        time.sleep(12)
        net.cable("one", 0, True)

    net.watch(40, pulled)
    net.leads("one")
    net.plays()
    time.sleep(3)
    whole("Theatre's in Arena", net.crossing(c), 3)


def another(net):
    """The cable goes into a third network with Theatre's subnet: nothing is given there, and it asks."""
    net.both()
    net.network("third", 110, 3)
    net.engine("one")
    net.join()
    net.leads("one")
    c = net.carry()
    net.plays()
    time.sleep(35)  # What was seen of Theatre is kept.
    net.kill("one")
    net.plug("one", 1, "third")
    sniff = Sniff(wire("one", 1), "198.51.100.11")
    net.engine("one")
    asks = until("it asks", 90, lambda: (net.facts("one").get("join") or {}).get("asks"))
    print("  ", net.clock("one"), asks["text"])
    time.sleep(3)
    given = {k: n for k, n in sniff.stop().items() if k[0] in (319, 320)}
    assert not given, f"PTP was sent into a network that is not known: {given}"
    assert net.crossing(c, 1)["packets"] == 0, "sent from a network that is not known"
    net.kill("one")
    net.plug("one", 1, "theatre")
    net.engine("one")
    net.plays()
    whole("Theatre's in Arena", net.crossing(c), 3)


def two(net):
    """A second computer joins the same two by mistake: one of them gives the time, and nothing is interrupted."""
    net.both()
    net.engine("one")
    net.join()
    net.leads("one")
    c = net.carry()
    net.plays()
    net.engine("two")
    net.look("two")

    def joins_too():
        said = net.facts("two", {"do": "join", "home": "Arena", "other": "Theatre", "ask": False})["said"]
        print("   the second:", said)
        time.sleep(25)
        print("  ", net.clock("one"), net.clock("two"))

    net.watch(35, joins_too)
    # What came over once is not brought back, nor over again.
    sources = [s for s in net.facts("two").get("streams", []) if s["name"].endswith("(Theatre)")]
    assert not sources, sources
    whole("Theatre's in Arena", net.crossing(c), 3)


def circle(net):
    """A second computer joins them the other way round: no circle, of time or of sound."""
    net.both()
    net.engine("one")
    net.join()
    net.leads("one")
    c = net.carry()
    net.plays()
    net.engine("back")
    look = net.look("back")
    print("   the look from Theatre:", look["why"] or look["then"])

    def joins_back():
        said = net.facts("back", {"do": "join", "home": "Theatre", "other": "Arena", "ask": False})["said"]
        print("   the other way:", said)
        time.sleep(25)
        print("  ", net.clock("one"), net.clock("back"))

    net.watch(35, joins_back)
    marked = [s for s in net.facts("back").get("streams", []) if s["name"].endswith("(Theatre)")]
    assert all(s["why"] for s in marked), marked
    whole("Theatre's in Arena", net.crossing(c), 3)


SCENARIOS = [off, joins, better, same_numbers, killed, cable, home_cable, another, two, circle]


def main():
    sys.stdout.reconfigure(line_buffering=True)
    global LAB, ENGINE
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("what", nargs="*")
    p.add_argument("--list", action="store_true")
    p.add_argument("--build", action="store_true", help="build the engine and the lab first")
    p.add_argument("--bin", default=str(TARGET / "release"), help="where anyway-route and lines-lab are")
    args = p.parse_args()
    if args.list:
        for s in SCENARIOS:
            print(f"{s.__name__}: {s.__doc__}")
        return 0
    if args.build:
        run("cargo", "build", "--release", "-p", "anyway-route-cli", "-p", "lines-lab", "--manifest-path", ROOT / "Cargo.toml")
    LAB, ENGINE = pathlib.Path(args.bin).resolve() / "lines-lab", pathlib.Path(args.bin).resolve() / "anyway-route"
    if not os.environ.get("JOIN_LAB_INSIDE"):
        env = dict(os.environ, JOIN_LAB_INSIDE="1")
        wrap = ["unshare", "-n"] if os.geteuid() == 0 else ["unshare", "-rn"]
        return subprocess.run(wrap + [sys.executable, *sys.argv], env=env).returncode
    known = {s.__name__: s for s in SCENARIOS}
    chosen, failed = [known[w] for w in args.what] or SCENARIOS, []
    for scenario in chosen:
        # A namespace of its own for each: nothing of the one before is left.
        if len(chosen) > 1:
            again = [sys.executable, sys.argv[0], scenario.__name__, "--bin", args.bin]
            if subprocess.run(["unshare", "-n"] + again).returncode:
                failed.append(scenario.__name__)
            continue
        print(f"== {scenario.__name__}: {scenario.__doc__}{'' if TIMED else ' (time not judged)'}", flush=True)
        net = Net()
        try:
            scenario(net)
            print("   passed", flush=True)
            if os.environ.get("JOIN_LAB_LOG"):
                for log in net.dir.glob("*/patch.engine.log"):
                    print(log.read_text(errors="replace"))
        except AssertionError as e:
            print(f"   FAILED: {e}", flush=True)
            for host in ("one", "two", "back"):
                log = net.dir / f"{host}.log"
                if log.exists():
                    print("\n--", host, json.dumps(net.facts(host)), *log.read_text(errors="replace").splitlines()[-25:], sep="\n", flush=True)
            failed.append(scenario.__name__)
        finally:
            net.end()
    if len(chosen) > 1:
        print(f"{len(chosen) - len(failed)} of {len(chosen)} passed" + (f"; failed: {', '.join(failed)}" if failed else ""))
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
