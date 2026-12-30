#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
"""Dante output blocks over a real network stack: sources, engines and a receiver as strict as a Dante
device (tools/lines-lab), each in a network namespace of its own on one bridge.

  scripts/test-dante-lines.py [--build] [SCENARIO ...]     all of them without a name; --list
  scripts/test-dante-lines.py bench --lines 16 --channels 8 [--seconds 60]
  scripts/test-dante-lines.py pi --interface ADDRESS --stream "NAME" [--stream ...] [--lines N]

The first two change nothing on this machine: they need Linux, unprivileged user namespaces, ip(8), tc(8),
nsenter(1) and unshare(1), and no root. PTP is served in those namespaces alone, in domain 42.

What a line carries, by which rules, and who sends it is judged everywhere. Time is judged only where the
audio threads may have real-time priority (`ulimit -r`): else a busy computer makes packets late, which says
nothing of the engine. The figures are printed all the same, and the receiver waits 60 ms, not 2.

`pi` runs one engine on a real interface, with lines that carry the streams named (as announced over SAP:
an AVIO in AES67 mode, say), and tells what the engine takes and says for as long as it runs. It leads PTP
only if nobody else does, as any engine that sends. The lines and their addresses are kept in --state
(default ./dante-lab), so that receivers subscribed to them once stay subscribed.
"""
import argparse
import json
import os
import pathlib
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
TARGET = pathlib.Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
HOSTS = {"clock": 5, "one": 11, "two": 12, "three": 13, "source": 21, "source2": 22, "receiver": 31}
TICK = os.sysconf("SC_CLK_TCK")


def real_time():
    child = "import os; os.sched_setscheduler(0, os.SCHED_FIFO, os.sched_param(10))"
    return subprocess.run([sys.executable, "-c", child], stderr=subprocess.DEVNULL).returncode == 0


TIMED = real_time()
DEADLINE_MS = 2 if TIMED else 60
# The longest a block is silent where its sender is gone: PEER_GONE_MS, a read, and the group heard empty
# (core/lines/tests: FAILOVER_MS), with 0.4 s for this computer. And where a person has it moved.
GONE_MS, MOVED_MS = 5_500, 1_900


def ip(host):
    return f"192.0.2.{HOSTS[host]}"


def run(*args):
    subprocess.run([str(a) for a in args], check=True)


def kept(command, path):
    """Starts it; what it says comes through a pipe that is always read, and is kept in the file."""
    p = subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)

    def copy():
        with open(path, "ab", buffering=0) as file:
            while said := os.read(p.stdout.fileno(), 65536):
                file.write(said)

    p.copies = threading.Thread(target=copy, daemon=True)
    p.copies.start()
    return p


class Net:
    """The namespaces, and what runs in them."""

    def __init__(self):
        self.holds, self.running, self.dir = {}, {}, pathlib.Path(tempfile.mkdtemp(prefix="dante-"))
        self.discovery = ["--discovery", "sap"]
        run("ip", "link", "set", "lo", "up")
        run("ip", "link", "add", "br0", "type", "bridge", "mcast_snooping", "0", "stp_state", "0")
        run("ip", "link", "set", "br0", "up")
        for host in HOSTS:
            # An engine sends on a wired link alone, and takes a veth for none: it is shown a network card
            # on a bus in the place where it looks (/sys/class/net). And each has a name of its own, as
            # DNS-SD would have to rename them else, which takes it seconds.
            card = self.dir / f"{host}.net" / "eth0"
            (card / "device").mkdir(parents=True)
            (card / "device" / "driver").symlink_to("/sys/bus/pci/drivers/lab")
            for name, holds in {"type": "1", "flags": "0x1003", "carrier": "1", "speed": "1000"}.items():
                (card / name).write_text(holds + "\n")
            own = f"mount --bind {card.parent} /sys/class/net && hostname lab-{host} && touch {self.dir}/{host}.up && exec sleep infinity"
            hold = subprocess.Popen(["unshare", "-n", "-m", "-u", "sh", "-c", own])
            self.holds[host] = hold
            while not (self.dir / f"{host}.up").exists():
                assert hold.poll() is None, "no namespace of its own"
                time.sleep(0.02)
            run("ip", "link", "add", f"v-{host}", "type", "veth", "peer", "name", "eth0", "netns", hold.pid)
            run("ip", "link", "set", f"v-{host}", "master", "br0", "up")
            self.inside(host, "ip", "link", "set", "lo", "up")
            self.inside(host, "ip", "addr", "add", f"{ip(host)}/24", "dev", "eth0")
            self.inside(host, "ip", "link", "set", "eth0", "up")
            self.inside(host, "ip", "route", "add", "224.0.0.0/4", "dev", "eth0")
        time.sleep(1.5)

    def enter(self, host):
        return ["nsenter", "-t", str(self.holds[host].pid), "-n", "-m", "-u"]

    def inside(self, host, *args):
        run(*self.enter(host), *args)

    def start(self, name, host, *args):
        p = kept(self.enter(host) + [str(a) for a in args], self.dir / f"{name}.log")
        self.running[name] = p
        return p

    def kill(self, name, how=signal.SIGKILL):
        p = self.running.pop(name, None)
        if p:
            p.send_signal(how)
            p.wait()
            p.copies.join(5)

    def link(self, host, up):
        run("ip", "link", "set", f"v-{host}", "up" if up else "down")

    def deaf(self, *hosts, on=True):
        """These hear nothing of each other; the others hear them all."""
        for host in hosts:
            run("ip", "link", "set", "dev", f"v-{host}", "type", "bridge_slave", "isolated", "on" if on else "off")

    def shape(self, host, *netem):
        """What leaves `host` is delayed or lost so; nothing: as it was."""
        subprocess.run(self.enter(host) + ["tc", "qdisc", "del", "dev", "eth0", "root"], stderr=subprocess.DEVNULL)
        if netem:
            self.inside(host, "tc", "qdisc", "add", "dev", "eth0", "root", "netem", *netem)

    def end(self):
        for name in list(self.running):
            self.kill(name)
        for hold in self.holds.values():
            hold.kill()
        shutil.rmtree(self.dir, ignore_errors=True)

    # What the scenarios are made of.

    def clock(self):
        self.start("clock", "clock", LAB, "clock", "--interface", ip("clock"), "--domain", 42)

    def sources(self, streams=1, channels=2, host="source", first=1):
        self.start(host, host, LAB, "source", "--interface", ip(host), "--domain", 42,
                   "--streams", streams, "--channels", channels, "--first", first)

    def document(self, engines=("one",), **options):
        args = [LAB, "document", "--address", ip("one")]
        for e in engines:
            args += ["--dir", self.dir / e]
        for name, value in options.items():
            for v in value if isinstance(value, (list, tuple)) else [value]:
                args += [f"--{name}", v]
        plan = subprocess.run([str(a) for a in args], check=True, capture_output=True, text=True).stdout
        (self.dir / "plan").write_text(plan)
        # The engines of a chain find each other by DNS-SD.
        self.discovery = ["--discovery", "sap"] if len(engines) == 1 else []
        return plan

    def engine(self, host="one", *more):
        return self.start(host, host, ENGINE, "run", "--interface", ip(host), "--domain", 42, "--card", "null",
                          "--patch", self.dir / host / "patch.toml", *self.discovery, "--no-web", *more)

    def press(self, to, *what, by="receiver"):
        """A person's press on the page of engine `to`: the order of the blocks that it holds after it."""
        command = [LAB, "press", "--to", f"{ip(to)}:65000", *what]
        done = subprocess.run(self.enter(by) + [str(a) for a in command], capture_output=True, text=True)
        assert done.returncode == 0, f"{what} on {to}: {done.stderr}"
        return done.stdout.strip()

    def id(self, host):
        return (self.dir / host / "device-id").read_text().strip()

    def hear(self, seconds, doing=lambda: None):
        """What the receiver hears in that time, while `doing` happens: one dict a line."""
        p = subprocess.Popen(self.enter("receiver") + [LAB, "receive", "--interface", ip("receiver"), "--domain", "42",
                             "--plan", str(self.dir / "plan"), "--seconds", str(seconds),
                             "--deadline-ms", str(DEADLINE_MS)],
                             stdout=subprocess.PIPE, text=True)
        assert p.stdout.readline().strip() == "ready"
        doing()
        lines = [json.loads(text) for text in p.stdout]
        assert p.wait() == 0
        return lines

    def settle(self, seconds=30):
        """Until every channel of every line is heard right, and nothing else."""
        end, heard = time.time() + seconds, None
        while time.time() < end:
            heard = self.hear(1)
            if all(l["packets"] > 850 and amiss(l) <= (0 if TIMED else 0.1) for l in heard):
                return
        raise AssertionError(f"not heard whole within {seconds} s: {heard}\n{self.said('one')}")

    def said(self, name):
        """The newest of what an engine keeps in its log, without the marks behind each entry's tab. What it
        prints may leave lines out; that is taken where there is no log."""
        for path in (self.dir / name / "patch.engine.log", self.dir / f"{name}.log"):
            if path.exists() and path.stat().st_size:
                lines = path.read_text(errors="replace").splitlines()[-40:]
                return "\n".join(line.split("\t")[0] for line in lines)
        return ""


def amiss(line):
    """The worst channel's part that is not the source's own audio."""
    of = zip(line["right"], line["silent"], line["other"])
    return max((s + o) / max(1, r + s + o) for r, s, o in of)


def ends_right(line, host=""):
    heard = [words for _, words in line["log"] if not words.startswith("a hole")]
    return bool(heard) and heard[-1].startswith("Right") and heard[-1].endswith(host)


def told(what, lines):
    first = lines[0]
    keys = ("packets", "twice", "differ", "broken", "late", "p999_us", "latest_us", "missing_ms", "holes", "longest_ms")
    worst = {k: max(l[k] for l in lines) for k in keys}
    silent = max(max(l["silent"]) for l in lines)
    wrong = max(max(l["wrong"]) for l in lines)
    print(f"   {what}: {json.dumps(worst)} silent_ms {silent} wrong_ms {wrong}")
    for at, words in first["log"][:8]:
        print(f"      {at:>7} ms {words}")


def right_or_silent(lines):
    """A wrong device never plays: what is neither right nor silence is a ramp of 1 ms where audio
    begins or ends; and every packet is by the rules."""
    for l in lines:
        assert not any(l["wrong"]) and max(l["other_run"]) <= 8, l
        assert l["broken"] == 0, l


def whole(lines):
    right_or_silent(lines)
    for l in lines:
        assert l["packets"] and amiss(l) <= (0 if TIMED else 0.05), l


def first_sound(net):
    "one source, one line: every bit, 3 ms later"
    net.clock(); net.sources(); net.document(); net.engine(); net.settle()
    heard = net.hear(20)
    told("20 s", heard)
    whole(heard)
    assert heard[0]["missing_ms"] <= (2 if TIMED else 200), heard


def leads(net):
    "nobody else serves PTP: a line lets the engine lead"
    net.document(); net.engine(); net.sources(); net.settle(60)
    heard = net.hear(10)
    told("10 s", heard)
    whole(heard)


def dead_source(net):
    "a source is killed, and comes back"
    net.clock(); net.sources(); net.document(); net.engine(); net.settle()

    def doing():
        time.sleep(3)
        net.kill("source")
        time.sleep(6)
        net.sources()

    heard = net.hear(30, doing)
    told("killed at 3 s, back at 9 s", heard)
    right_or_silent(heard)
    line = heard[0]
    assert ends_right(line), line["log"]
    assert 5_000 < line["silent"][0] < 13_000, line
    assert line["longest_ms"] <= (3 if TIMED else 100), "the line itself goes on"


def two_sources(net):
    "one of a line's two sources dies: the other channel is not touched"
    net.clock(); net.sources(1, 1); net.sources(1, 1, "source2", 2)
    net.document(streams=2, wide=1); net.engine(); net.settle()

    def doing():
        time.sleep(3)
        net.kill("source2")

    heard = net.hear(10, doing)
    told("the second dies at 3 s", heard)
    line = heard[0]
    assert line["silent"][0] <= (0 if TIMED else 300), line
    assert line["silent"][1] > 5_000 and not any(line["wrong"]), line


def loss(net):
    "one packet of the source in fifty is lost, then none"
    net.clock(); net.sources(); net.document(); net.engine(); net.settle()
    net.shape("source", "loss", "2%")
    heard = net.hear(15)
    told("2 % lost", heard)
    line = heard[0]
    assert not any(line["wrong"]) and line["broken"] == 0 and line["longest_ms"] <= (3 if TIMED else 100), line
    lost = line["packets"] - line["right"][0]
    assert 100 < lost < 1_500, "what is lost is silence, and that alone"
    net.shape("source")
    time.sleep(1)
    whole(net.hear(5))


def jitter(net):
    "the source's packets come up to 2 ms late, then up to 6: at 5 ms the first is whole, the second said"
    net.clock(); net.sources(); net.document(); net.engine(); net.settle()
    net.shape("source", "delay", "1ms", "900us")
    heard = net.hear(15)
    told("0.1 to 1.9 ms", heard)
    right_or_silent(heard)
    assert amiss(heard[0]) <= (0 if TIMED else 0.05), heard
    net.shape("source", "delay", "5ms")
    heard = net.hear(12)
    told("5 ms", heard)
    assert heard[0]["right"][0] < 200, "nothing of it can go out in time"
    assert "too late for a delay of 5 ms: choose 10 ms" in net.said("one"), net.said("one")
    net.shape("source")
    time.sleep(3)
    whole(net.hear(5))


def overloaded(net):
    "the engine shares one processor with busy programs: that its packets leave too late is said"
    net.clock(); net.sources(1, 2)
    net.document(delay=10); engine = net.engine("one"); net.settle()
    one = {min(os.sched_getaffinity(0))}
    for task in os.listdir(f"/proc/{engine.pid}/task"):
        os.sched_setaffinity(int(task), one)
    busy = [subprocess.Popen([sys.executable, "-c", f"import os\nos.sched_setaffinity(0, {one})\nwhile True: pass"]) for _ in range(12)]
    try:
        end = time.time() + 90
        while "leave this computer too late" not in net.said("one"):
            assert time.time() < end, net.said("one")
            time.sleep(1)
    finally:
        for p in busy:
            p.kill()
            p.wait()
    print("  ", next(l for l in net.said("one").splitlines() if "leave this computer too late" in l))


def killed(net):
    "the only engine is killed and started again: the same stream goes on"
    net.clock(); net.sources(); net.document(); net.engine(); net.settle()

    def doing():
        time.sleep(3)
        net.kill("one")
        net.engine()

    heard = net.hear(20, doing)
    told("killed at 3 s, started at once", heard)
    right_or_silent(heard)
    line = heard[0]
    assert ends_right(line), line["log"]
    assert line["foreign"] == 0 and line["longest_ms"] < 15_000, line


def sent_by(lines, *hosts):
    """Each block by one engine alone: these, in the blocks' order; None: nobody."""
    by = [[a for a, n in l["senders"].items() if n] for l in lines]
    want = [[ip(h)] if h else [] for h in hosts]
    assert by == want, f"sent by {by}, not {want}"


def moved(net, what, seconds, doing, to, longest):
    """The first block goes to `to` while `doing` happens, never sent twice: how long nobody sent it."""
    heard = net.hear(seconds, doing)
    told(what, heard)
    right_or_silent(heard)
    for l in heard:
        assert l["twice"] == 0 and l["longest_ms"] <= longest, l
    assert ends_right(heard[0], ip(to)), heard[0]["log"]
    return heard[0]["longest_ms"]


def pair(net, **options):
    net.clock(); net.sources(options.get("streams", 1), options.get("wide", 2))
    net.document(("one", "two"), **options)
    net.engine("one"); net.settle(); net.engine("two"); time.sleep(8)
    heard = net.hear(3)
    whole(heard)
    sent_by(heard, *["one"] * len(heard))


def takeover(net):
    "of two engines the one that sends is killed, 4 times; back, it takes nothing"
    pair(net)
    holes = []
    for n in range(4):
        first, other = ("one", "two") if n % 2 == 0 else ("two", "one")

        def doing():
            time.sleep(1)
            net.kill(first)

        holes.append(moved(net, f"{first} killed at 1 s", 8, doing, other, GONE_MS))
        net.engine(first)
        time.sleep(6)
        heard = net.hear(2)
        whole(heard)
        sent_by(heard, other)
    print(f"   holes in ms, each time: {holes}")


def power_cut(net):
    "the sending computer loses its power: its link and all with it"
    pair(net)

    def doing():
        time.sleep(1)
        net.link("one", False)
        net.kill("one")

    moved(net, "cut at 1 s", 9, doing, "two", GONE_MS)
    net.link("one", True)


def homes_on_two_nodes(net):
    "blocks of 1, 2, 4 and 8 channels, their homes on two nodes in turn: each sent by its home"
    for size in (1, 2, 4, 8):
        net.clock(); net.sources(1, 8)
        net.document(("one", "two"), lines=4, channels=size, wide=8, home=(1, 2))
        net.engine("one", *NODE); net.engine("two", *NODE)
        net.settle()
        heard = net.hear(3)
        told(f"{size} channels", heard)
        whole(heard)
        sent_by(heard, "one", "two", "one", "two")
        for name in list(net.running):
            net.kill(name)
        for host in ("one", "two"):
            shutil.rmtree(net.dir / host)


NODE = ("--kind", "node", "--profile", "small")


def conductor_joins(net):
    "a conductor, primary in the chain, starts while a node sends: nothing moves for 30 s"
    net.clock(); net.sources(); net.document(("one", "two"), lines=2, primary=2)
    net.engine("one", *NODE); net.settle()

    def doing():
        time.sleep(1)
        net.engine("two", "--kind", "conductor")

    heard = net.hear(31, doing)
    told("joined at 1 s", heard)
    whole(heard)
    sent_by(heard, "one", "one")


def home_returns(net):
    "the home is back after a failure: the backup goes on sending, and nothing is interrupted"
    pair(net)
    net.kill("one"); time.sleep(7); net.settle()

    def doing():
        time.sleep(1)
        net.engine("one")

    heard = net.hear(16, doing)
    told("back at 1 s", heard)
    whole(heard)
    sent_by(heard, "two")


def conductor_drops_no_secondary(net):
    "a conductor with 10 blocks is cut off, and two nodes of 4 remain: the top 8 play, the bottom 2 are said silent"
    net.clock(); net.sources(); net.document(("one", "two", "three"), lines=10, home=3)
    net.engine("three", "--kind", "conductor"); net.settle()
    net.engine("one", *NODE); net.engine("two", *NODE); time.sleep(6)

    def doing():
        time.sleep(1)
        net.link("three", False)

    heard = net.hear(9, doing)
    told("cut at 1 s, the worst of 10", heard)
    right_or_silent(heard)
    assert all(l["twice"] == 0 for l in heard), heard
    assert all(l["longest_ms"] <= GONE_MS for l in heard[:8]), heard
    heard = net.hear(3)
    sent_by(heard, *["one"] * 4, *["two"] * 4, None, None)
    time.sleep(8)
    for name in ("Lab Amp 9", "Lab Amp 10"):
        said = f"{name} is silent: Lab 3 is offline, and the engines left have no room for it"
        assert said in net.said("one"), (said, net.said("one"))


def reorder_while_down(net):
    "the order is changed while a node is off: back, it takes the new order, and nothing that plays moves"
    net.clock(); net.sources(); net.document(("one", "two"), lines=4, home=(1, 2))
    net.engine("one"); net.engine("two"); net.settle()
    net.kill("two"); time.sleep(7); net.settle()
    assert net.press("one", "--order", "4,3,2,1") == "4,3,2,1"

    def doing():
        time.sleep(1)
        net.engine("two")

    heard = net.hear(12, doing)
    told("back at 1 s, the worst of 4", heard)
    whole(heard)
    sent_by(heard, *["one"] * 4)
    assert net.press("two") == "4,3,2,1"


def pass_offline_backup(net):
    "a change made while the backup was off reaches it through the third engine, the one that was asked being gone"
    net.clock(); net.sources(); net.document(("one", "two", "three"), lines=2)
    for host in ("one", "two", "three"):
        net.engine(host)
    net.settle()
    net.kill("three")
    net.press("two", "--order", "2,1"); time.sleep(3)
    net.kill("two")
    net.engine("three"); time.sleep(6)
    assert net.press("three") == "2,1"
    whole(net.hear(2))


def apart_both_changed(net):
    "both are changed while they are cut apart: joined again they hold one order, and say which was lost"
    net.clock(); net.sources(); net.document(("one", "two"), lines=3)
    net.engine("one"); net.settle(); net.engine("two"); time.sleep(8)
    net.link("two", False); time.sleep(1)
    net.press("one", "--order", "2,1,3")
    net.press("two", "--order", "3,1,2", by="two")
    time.sleep(5)
    net.link("two", True); time.sleep(10)
    held = net.press("one"), net.press("two")
    assert held in (("2,1,3",) * 2, ("3,1,2",) * 2), held
    whole(net.hear(3))


def take_over_now(net):
    "Take over now, 6 times in turn on two engines: never two senders, and how long nobody sends"
    pair(net)
    gaps = []
    for n in range(6):
        to = "two" if n % 2 == 0 else "one"

        def doing():
            time.sleep(1)
            net.press("one" if n % 3 else "two", "--take-over", net.id(to))

        gaps.append(moved(net, f"to {to} at 1 s", 5, doing, to, MOVED_MS))
    print(f"   gaps in ms: {gaps}, median {sorted(gaps)[3]}")


def rebalance(net):
    "after a failure Rebalance puts each block back on its home, and a second one moves nothing"
    pair(net)
    net.kill("one"); time.sleep(6); net.engine("one"); time.sleep(6)

    def doing():
        time.sleep(1)
        net.press("two", "--rebalance", "yes")

    print(f"   gap {moved(net, 'pressed at 1 s', 6, doing, 'one', MOVED_MS)} ms")
    heard = net.hear(6, doing)
    whole(heard)
    sent_by(heard, "one")


def cut_apart(net):
    "the two are cut off from each other's sight, both send, and join again: one sends then"
    pair(net)

    def doing():
        time.sleep(1)
        net.link("two", False)
        time.sleep(8)
        net.link("two", True)

    heard = net.hear(18, doing)
    told("cut at 1 s, joined at 9 s", heard)
    right_or_silent(heard)
    line = heard[0]
    # The one with the lower place gives way as soon as it is sure of the other (docs/dante-lines-file.md).
    assert line["twice"] <= (700 if TIMED else 800) and line["longest_ms"] <= (20 if TIMED else 200), line
    assert amiss(line) < 0.05, line
    heard = net.hear(3)
    sent_by(heard, "one")
    whole(heard)


def stranger(net):
    "a device that was at a line's address first keeps the line from starting, and is named"
    plan = net.document().split()
    net.clock()
    net.start("stranger", "source2", sys.executable, "-c", STRANGER, plan[0], plan[1], ip("source2"))
    net.sources(); net.engine()
    time.sleep(12)
    said = net.said("one")
    assert f"{ip('source2')} already sends to Lab Amp 1's address" in said, said
    assert net.hear(2)[0]["packets"] == 0
    net.kill("stranger")
    net.settle()


STRANGER = """
import socket, struct, sys, time
group, port, own = sys.argv[1], int(sys.argv[2]), sys.argv[3]
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
s.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_IF, socket.inet_aton(own))
n = 0
while True:
    s.sendto(struct.pack('>BBHII', 0x80, 97, n & 0xffff, (n * 48) & 0xffffffff, 77) + bytes(288), (group, port))
    n += 1
    time.sleep(0.001)
"""


def full(net):
    "16 lines of 8 channels from 16 sources of 8"
    net.clock(); net.sources(16, 8)
    net.document(lines=16, channels=8, streams=16, wide=8); net.engine(); net.settle(60)
    heard = net.hear(20)
    told("20 s, the worst of 16", heard)
    right_or_silent(heard)
    silent = sum(sum(l["silent"]) for l in heard)
    every = sum(sum(l["right"]) for l in heard)
    print(f"   {silent} of {silent + every} channel-milliseconds silent")
    assert silent * (1_000 if TIMED else 20) < every, silent


def full_takeover(net):
    "the same from two computers, and the one that sends is killed"
    pair(net, lines=16, channels=8, streams=16, wide=8)

    def doing():
        time.sleep(1)
        net.kill("one")

    heard = net.hear(10, doing)
    told("killed at 1 s, the worst of 16", heard)
    right_or_silent(heard)
    assert all(ip("two") in l["senders"] and l["twice"] == 0 for l in heard), heard
    assert max(l["longest_ms"] for l in heard) <= GONE_MS + 1_600, heard


def goes_deaf(net):
    "the one that sends stops hearing the source, which the other hears: it keeps the block, and the other says so"
    pair(net)
    net.deaf("one", "source")
    time.sleep(12)
    heard = net.hear(3)
    told("12 s after", heard)
    sent_by(heard, "one")
    assert "silent, and this computer has audio for it" in net.said("two"), net.said("two")


def one_channel_deaf(net):
    "it hears one of a line's two sources no more: it keeps the line, and the other computer says so"
    net.clock(); net.sources(1, 1); net.sources(1, 1, "source2", 2)
    net.document(("one", "two"), streams=2, wide=1)
    net.engine("one"); net.settle(); net.engine("two"); time.sleep(8)
    net.deaf("one", "source2")
    time.sleep(12)
    heard = net.hear(3)
    told("12 s after", heard)
    assert list(heard[0]["senders"]) == [ip("one")], heard
    assert "with channel 2 silent, and this computer has audio for it" in net.said("two"), net.said("two")


def half_dead(net):
    "most packets of the one that sends are lost, then all of them come late: the other one says so"
    pair(net)
    # A backup listens every 5 s, and says it of two windows together.
    net.shape("one", "loss", "60%")
    told("60 % lost", net.hear(25))
    said = net.said("two")
    assert re.search(r"of 100 packets of Lab Amp 1 (.* )?from 192.0.2.11 only \d+ arrive here", said), said
    net.shape("one", "delay", "100ms")
    told("100 ms late", net.hear(25))
    assert re.search(r"packets of Lab Amp 1 (.* )?from 192.0.2.11 are \d+ ms late", net.said("two")), net.said("two")
    assert "nothing listens there" not in net.said("two"), net.said("two")


def quiet(net):
    "nothing is touched for 120 s: nobody takes over"
    pair(net)
    heard = net.hear(120)
    told("120 s", heard)
    assert list(heard[0]["senders"]) == [ip("one")], heard
    assert "gives way" not in net.said("two"), net.said("two")


SCENARIOS = [first_sound, leads, dead_source, two_sources, loss, jitter, overloaded, killed, takeover, power_cut, cut_apart,
             homes_on_two_nodes, conductor_joins, home_returns, conductor_drops_no_secondary, reorder_while_down,
             pass_offline_backup, apart_both_changed, take_over_now, rebalance, goes_deaf, one_channel_deaf, half_dead, quiet, stranger, full, full_takeover]


class Took:
    """What a process takes, by thread: processor time and memory, from /proc."""

    def __init__(self, pid):
        self.pid, self.at = pid, time.time()
        self.was = self.threads()

    def threads(self):
        out = {}
        for task in pathlib.Path(f"/proc/{self.pid}/task").iterdir():
            try:
                text = (task / "stat").read_text()
            except OSError:
                continue
            name, rest = text[text.index("(") + 1:text.rindex(")")], text[text.rindex(")") + 2:].split()
            out[task.name] = (name, int(rest[11]) + int(rest[12]))
        return out

    def since(self):
        now, at = self.threads(), time.time()
        span = (at - self.at) * TICK
        by = {}
        for task, (name, ticks) in now.items():
            kind = re.sub(r"[-_ ]?\d+$", "", name)
            count, used = by.get(kind, (0, 0))
            by[kind] = (count + 1, used + ticks - self.was.get(task, (name, 0))[1])
        self.at, self.was = at, now
        status = pathlib.Path(f"/proc/{self.pid}/status").read_text()
        memory = {k: int(re.search(rf"{k}:\s+(\d+)", status).group(1)) / 1024 for k in ("VmRSS", "VmHWM", "RssAnon")}
        busy = {k: (n, round(100 * t / span, 2)) for k, (n, t) in by.items() if t}
        return round(sum(t for _, t in busy.values()), 2), busy, memory


def queued(pid):
    """What the system holds for the process's sockets, in KB: in all, and in the largest."""
    rows = pathlib.Path(f"/proc/{pid}/net/udp").read_text().splitlines()[1:]
    all_ = [int(row.split()[4].split(":")[1], 16) / 1024 for row in rows]
    return round(sum(all_)), round(max(all_, default=0))


def bench(net, args):
    net.clock()
    if args.lines == 0:
        # What the engine takes with no line, to compare.
        (net.dir / "one").mkdir()
        engine = net.engine("one", *(["--profile", "small"] if args.small else []))
        time.sleep(20)
        took = Took(engine.pid)
        time.sleep(args.seconds)
        whole_, by, memory = took.since()
        print(f"   no line, {args.seconds} s: processor {whole_} % of one core; {by}")
        print(f"   memory MB {({k: round(v, 1) for k, v in memory.items()})}")
        return
    net.sources(args.lines, args.channels)
    net.document(lines=args.lines, channels=args.channels, streams=args.lines, wide=args.channels, delay=args.delay)
    engine = net.engine("one", *(["--profile", "small"] if args.small else []))
    net.settle(60)
    # (nsenter became the engine.)
    took = Took(engine.pid)
    held = []

    def look():
        end = time.time() + args.seconds - 1
        while time.time() < end:
            time.sleep(0.25)
            held.append(queued(engine.pid))

    heard = net.hear(args.seconds, look)
    whole_, by, memory = took.since()
    told(f"{args.lines} lines of {args.channels}, {args.seconds} s", heard)
    print(f"   held by the system for its sockets, KB: worst {max(a for a, _ in held)}, one socket {max(b for _, b in held)}")
    print(f"   processor {whole_} % of one core; by thread (how many, %): {by}")
    print(f"   memory MB {({k: round(v, 1) for k, v in memory.items()})}")


def pi(args):
    state = pathlib.Path(args.state).resolve()
    if not (state / "dante.toml").exists():
        ask = [str(LAB), "document", "--dir", str(state), "--address", args.interface, "--lines", str(args.lines),
               "--channels", str(args.channels), "--wide", str(args.wide), "--delay", str(args.delay)]
        for name in args.stream:
            ask += ["--stream", name]
        plan = subprocess.run(ask, check=True, capture_output=True, text=True).stdout
        (state / "plan").write_text(plan)
    for n, line in enumerate((state / "plan").read_text().splitlines(), 1):
        group, port, _, channels, *_ = line.split()
        print(f"Anyway Out {n}: {group}:{port}, {channels} channels. Subscribe a receiver to it once, in Dante Controller")
    command = [str(ENGINE), "run", "--interface", args.interface, "--domain", str(args.domain), "--card", "null",
               "--patch", str(state / "patch.toml"), "--no-web"] + (["--profile", "small"] if args.small else [])
    engine = kept(command, state / "engine.log")
    try:
        time.sleep(10)
        took, end = Took(engine.pid), time.time() + args.seconds
        said = 0
        while time.time() < end and engine.poll() is None:
            time.sleep(min(60, max(1, end - time.time())))
            whole_, by, memory = took.since()
            print(time.strftime("%H:%M:%S"), f"{whole_} % of one core", by, {k: round(v, 1) for k, v in memory.items()}, flush=True)
            lines = (state / "engine.log").read_text(errors="replace").splitlines()
            for line in lines[said:]:
                if "alert" in line or "Dante output blocks" in line or "Anyway Out" in line:
                    print("   ", line, flush=True)
            said = len(lines)
    finally:
        engine.send_signal(signal.SIGTERM)
        engine.wait()


def main():
    global LAB, ENGINE
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("what", nargs="*")
    p.add_argument("--list", action="store_true")
    p.add_argument("--build", action="store_true", help="build the engine and the lab first")
    p.add_argument("--bin", default=str(TARGET / "release"), help="where anyway-route and lines-lab are")
    p.add_argument("--lines", type=int, default=1)
    p.add_argument("--channels", type=int, default=2)
    p.add_argument("--wide", type=int, default=2, help="pi: channels used of each stream")
    p.add_argument("--delay", type=int, default=5, choices=(5, 10))
    p.add_argument("--seconds", type=float, default=60)
    p.add_argument("--small", action="store_true", help="the engine with --profile small")
    p.add_argument("--interface")
    p.add_argument("--domain", type=int, default=0, help="pi: the PTP domain of the house (Dante's AES67: 0)")
    p.add_argument("--stream", action="append", default=[])
    p.add_argument("--state", default="dante-lab")
    args = p.parse_args()
    if args.list:
        for s in SCENARIOS:
            print(f"{s.__name__}: {s.__doc__}")
        return 0
    if args.build:
        run("cargo", "build", "--release", "-p", "anyway-route-cli", "-p", "lines-lab", "--manifest-path", ROOT / "Cargo.toml")
    LAB, ENGINE = pathlib.Path(args.bin) / "lines-lab", pathlib.Path(args.bin) / "anyway-route"
    if args.what == ["pi"]:
        if not args.interface or not args.stream:
            p.error("pi needs --interface and --stream")
        return pi(args)
    if not os.environ.get("DANTE_LAB_INSIDE"):
        env = dict(os.environ, DANTE_LAB_INSIDE="1")
        wrap = ["unshare", "-n"] if os.geteuid() == 0 else ["unshare", "-rn"]
        return subprocess.run(wrap + [sys.executable, *sys.argv], env=env).returncode
    if args.what == ["bench"]:
        chosen = [lambda net: bench(net, args)]
        chosen[0].__name__ = "bench"
    else:
        known = {s.__name__: s for s in SCENARIOS}
        chosen = [known[w] for w in args.what] or SCENARIOS
    failed = []
    for scenario in chosen:
        # A namespace of its own for each: nothing of the one before is left.
        if len(chosen) > 1:
            again = [sys.executable, sys.argv[0], scenario.__name__, "--bin", args.bin]
            wrap = ["unshare", "-n"]
            if subprocess.run(wrap + again).returncode:
                failed.append(scenario.__name__)
            continue
        print(f"== {scenario.__name__}: {scenario.__doc__ or ''}{'' if TIMED else ' (time not judged)'}", flush=True)
        net = Net()
        try:
            scenario(net)
            print("   passed", flush=True)
        except AssertionError as e:
            logs = "\n--\n".join(net.said(host) for host in ("one", "two", "three"))
            print(f"   FAILED: {e}\n{logs}", flush=True)
            failed.append(scenario.__name__)
        finally:
            net.end()
    if len(chosen) > 1:
        print(f"{len(chosen) - len(failed)} of {len(chosen)} passed" + (f"; failed: {', '.join(failed)}" if failed else ""))
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
