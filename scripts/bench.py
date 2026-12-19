#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
"""Patches a running Anyway Route engine over AES70, for trying it out.

Usage: bench.py HOST [--port N] COMMAND

  list                                  the subscriptions, with their outputs and state
  add NAME CHANNEL:OUTPUT...            subscribe to the stream called NAME
  map ID CHANNEL:OUTPUT...              replace what a subscription plays on
  enable ID | disable ID | delete ID
  states                                the fine states the engine keeps
  counters                              each endpoint's counter set (lost, late, gaps, resyncs)
  history [N]                           the engine's last N history lines (default 20)

Channels and outputs count from 1. HOST and --port are where the engine listens (65000
unless it was started with another port). Anyway Route has no login: anyone who can reach the port
can patch.

AES70py (MIT) carries the connection and the OCP.1 framing. It must be importable, or
the environment variable AES70PY must name its source tree (the folder that holds the
package "aes70", or its parent "src"). AES70py also needs the Python package "promise" and
Python 3.12 or newer.

AES70py has no class for the media transport application nor for a media stream endpoint, so
the parameters of every command here are encoded by hand (OCP.1: big-endian numbers, a string
as a 16-bit character count and UTF-8, a list as a 16-bit count and its items) and sent with
AES70py's raw command call. docs/aes70.md has the layouts.

Exit status: 0 done, 1 the engine refused or did not answer, 2 bad arguments,
3 AES70py could not be loaded.
"""
import argparse
import asyncio
import contextlib
import io
import os
import struct
import sys
import time
import unicodedata

TRANSPORT_ROLE = "Streams"
DEVICE_ROLE = "Anyway Device"
PATIENCE = 5.0

# OcaMediaTransportApplication methods (level 3).
GET_ENDPOINTS, GET_ENDPOINT_STATUSES, ADD_ENDPOINT = 21, 23, 25
DELETE_ENDPOINT, APPLY_ENDPOINT_COMMAND, SET_ENDPOINT_CHANNEL_MAP = 26, 27, 30
GET_ENDPOINT_COUNTER_SETS = 34
# AnywayDevice's methods (level 3), from the device core's register (anyway-control-face's
# NUMBERS.md).
GET_STATES, GET_HISTORY = 2, 8
# OcaRoot.GetRole (level 1).
GET_ROLE = 5

COMMAND_CONNECT_AND_START, COMMAND_STOP_AND_DISCONNECT = 3, 5
DIRECTION_INPUT, DIRECTION_OUTPUT = 1, 2
STATE_NAMES = {0: "Unknown", 1: "NotReady", 2: "Ready", 3: "Connected", 4: "Running", 5: "ErrorHalt"}
FINE_NAMES = {
    0: "disabled", 1: "missing", 2: "found", 3: "receiving",
    4: "conflict", 5: "format mismatch", 6: "no output device", 7: "no outputs",
}


def load_aes70py():
    """Imports AES70py from the normal path or from AES70PY. Exits with 3 and a message
    when it cannot."""
    try:
        import aes70  # noqa: F401
    except ImportError:
        where = os.environ.get("AES70PY")
        if not where:
            fail_load("AES70py is not importable and AES70PY is not set")
        for candidate in (where, os.path.join(where, "src")):
            if os.path.isdir(os.path.join(candidate, "aes70")):
                sys.path.insert(0, candidate)
                break
        else:
            fail_load("AES70PY=%s holds no folder called aes70 (nor does its src folder)" % where)
    try:
        from aes70.ocp1.commandrrq import CommandRrq
        from aes70.controller.remote_device import RemoteDevice
        from aes70.controller.remote_error import RemoteError
        from aes70.controller.tcp_connection import connect
        from aes70.ocp1.restwithoffset import RestWithOffset
    except ImportError as e:
        fail_load("AES70py cannot be loaded (%s); it needs Python 3.12 or newer and the "
                  "package 'promise'" % e)
    return CommandRrq, RemoteDevice, RemoteError, connect, RestWithOffset


def fail_load(why):
    print("bench.py: %s. Point AES70PY at an AES70py source tree, or install AES70py." % why,
          file=sys.stderr)
    sys.exit(3)


class Raw(bytearray):
    """Raw command parameters, in the shape AES70py's Command wants (it asks for byte_length)."""

    @property
    def byte_length(self):
        return len(self)


class Refused(Exception):
    """The engine answered with an error, or not at all."""


# --- OCP.1 encoding, by hand -------------------------------------------------------------

def u8(v): return struct.pack("!B", v)
def u16(v): return struct.pack("!H", v)
def u32(v): return struct.pack("!I", v)
def f32(v): return struct.pack("!f", v)
def clean(text):
    """TEXT with each control character shown as U+FFFD: what a stream's sender called it
    must not be able to move the cursor or forge a line on this terminal."""
    return "".join(chr(0xFFFD) if unicodedata.category(c) == "Cc" else c for c in text)


def string(s): return u16(len(s)) + s.encode("utf-8")
def blob(b): return u16(len(b)) + bytes(b)


class Reader:
    def __init__(self, data):
        self.data, self.pos = bytes(data), 0

    def take(self, n):
        if self.pos + n > len(self.data):
            raise Refused("the answer is shorter than expected")
        out = self.data[self.pos:self.pos + n]
        self.pos += n
        return out

    def u8(self): return self.take(1)[0]
    def u16(self): return struct.unpack("!H", self.take(2))[0]
    def u32(self): return struct.unpack("!I", self.take(4))[0]
    def u64(self): return struct.unpack("!Q", self.take(8))[0]
    def f32(self): return struct.unpack("!f", self.take(4))[0]
    def string(self): return clean(self.take(self.u16_chars()).decode("utf-8", "replace"))
    def blob(self): return self.take(self.u16())

    def u16_chars(self):
        """A string is counted in characters; read that many characters' bytes."""
        count, start = self.u16(), self.pos
        end = start
        for _ in range(count):
            lead = self.data[end] if end < len(self.data) else 0
            end += 1 if lead < 0x80 else 2 if lead < 0xE0 else 3 if lead < 0xF0 else 4
        self.pos = start
        return end - start


def adaptation(name):
    return ("anyway-route-stream 1\nname: %s\n" % name).encode("utf-8")


def channel_map(pairs):
    return u16(len(pairs)) + b"".join(u16(c) + u8(DIRECTION_OUTPUT) + u16(o) for c, o in pairs)


def endpoint(name, pairs):
    """An OcaMediaStreamEndpoint for a new input endpoint called NAME."""
    return (
        u32(0) + blob(b"") + u8(DIRECTION_INPUT) + string(name)
        + u16(0) + u16(0)                       # network assignments, stream mode capabilities
        + u32(0) + u8(1) + channel_map(pairs)   # clock object, dynamic map, the map
        + f32(0.0)                              # alignment level
        + u8(0) + string("") + f32(0.0) + u16(0) + f32(0.0)   # current stream mode: none
        + u8(0) + u8(0)                         # security, cast mode
        + blob(adaptation(name)) + u16(0)       # adaptation data, redundant set
    )


def read_endpoint(r):
    e = {"id": r.u32(), "external": r.blob()}
    r.u8()                                      # direction
    e["label"] = r.string()
    for _ in range(2):                          # two lists of 16-bit IDs
        for _ in range(r.u16()):
            r.u16()
    r.u32()                                     # clock object
    r.u8()                                      # map is dynamic
    e["map"] = []
    for _ in range(r.u16()):
        channel = r.u16()
        r.u8()
        e["map"].append((channel, r.u16()))
    r.f32()                                     # alignment level
    r.u8(); r.string(); r.f32(); r.u16(); r.f32()   # stream mode
    r.u8(); r.u8()                              # security, cast mode
    text = r.blob().decode("utf-8", "replace")
    e["name"] = clean(next((l[6:] for l in text.splitlines() if l.startswith("name: ")), "?"))
    e["redundant_set"] = r.u16()
    return e


def parse_map(words):
    pairs = []
    for w in words:
        try:
            channel, output = (int(x) for x in w.split(":"))
        except ValueError:
            raise SystemExit("bench.py: '%s' is not CHANNEL:OUTPUT" % w)
        if channel < 1 or output < 1:
            raise SystemExit("bench.py: channels and outputs count from 1: '%s'" % w)
        pairs.append((channel, output))
    return pairs


# --- the connection ----------------------------------------------------------------------

class Engine:
    def __init__(self, host, port):
        (self.CommandRrq, RemoteDevice, self.RemoteError, connect,
         self.RestWithOffset) = load_aes70py()
        try:
            with contextlib.redirect_stdout(io.StringIO()):
                self.device = RemoteDevice(connect(host=host, port=port))
        except OSError as e:
            raise Refused("cannot reach %s:%d: %s" % (host, port, e))
        self.transport = self.anyway = None

    async def call(self, ono, level, index, count=0, params=b"", answers=True):
        """One command with raw parameters; the raw parameters of the answer, if it has any
        (answers=False for a method that returns nothing: AES70py cannot resolve an empty
        answer when it is told to expect one)."""
        # AES70py's ObjectBase.sendCommandRrq does not match RemoteDevice.send_command in
        # the checkout this was tried with, so the command is made and sent directly.
        command = self.CommandRrq(ono, level, index, count, Raw(params))
        try:
            with contextlib.redirect_stdout(io.StringIO()):
                answer = await asyncio.wait_for(
                    self.device.send_command(
                        command, [self.RestWithOffset(0)] if answers else [], None), PATIENCE)
        except self.RemoteError as e:
            raise Refused("the engine answered %s" % e)
        except (TimeoutError, asyncio.TimeoutError):
            raise Refused("no answer within %.0f s" % PATIENCE)
        return Reader(answer if answers else b"")

    async def role_of(self, ono):
        return (await self.call(ono, 1, GET_ROLE, 0)).string()

    async def find(self):
        """The transport and AnywayDevice objects, found by role in the root block (100)."""
        try:
            with contextlib.redirect_stdout(io.StringIO()):
                members = await asyncio.wait_for(self.device.Root.GetMembers(), PATIENCE)
        except self.RemoteError as e:
            raise Refused("the engine answered %s" % e)
        except (TimeoutError, asyncio.TimeoutError):
            raise Refused("no answer within %.0f s" % PATIENCE)
        for m in members:
            ono = m["ONo"] if isinstance(m, dict) else m.ONo
            role = await self.role_of(ono)
            if role == TRANSPORT_ROLE:
                self.transport = ono
            elif role == DEVICE_ROLE:
                self.anyway = ono
        if self.transport is None or self.anyway is None:
            raise Refused("this does not look like an Anyway device: no objects with the roles "
                          "'%s' and '%s' in its root block" % (TRANSPORT_ROLE, DEVICE_ROLE))


# --- the commands ------------------------------------------------------------------------

def clock(unix_ms):
    s = unix_ms // 1000 % 86400
    return "%02d:%02d:%02d" % (s // 3600, s % 3600 // 60, s % 60)


def show_map(pairs):
    return " ".join("%d:%d" % p for p in pairs) or "no outputs"


async def cmd_list(engine, args):
    endpoints = await engine.call(engine.transport, 3, GET_ENDPOINTS)
    statuses = await engine.call(engine.transport, 3, GET_ENDPOINT_STATUSES)
    state = {}
    for _ in range(statuses.u16()):
        key = statuses.u32()
        state[key] = (statuses.u8(), statuses.u16())
    count = endpoints.u16()
    for _ in range(count):
        e = read_endpoint(endpoints)
        s, code = state.get(e["id"], (0, 0))
        extra = " (error %d)" % code if code else ""
        print("[%d] %s  channel:output %s  %s%s" % (
            e["id"], e["name"], show_map(e["map"]), STATE_NAMES.get(s, s), extra))
    if count == 0:
        print("no subscriptions")


async def cmd_add(engine, args):
    pairs = parse_map(args.map)
    params = endpoint(args.name, pairs) + u8(4)    # initial status Running: enabled
    answer = await engine.call(engine.transport, 3, ADD_ENDPOINT, 2, params)
    print("added [%d] %s" % (read_endpoint(answer)["id"], clean(args.name)))


async def cmd_map(engine, args):
    params = u32(args.id) + channel_map(parse_map(args.map))
    await engine.call(engine.transport, 3, SET_ENDPOINT_CHANNEL_MAP, 2, params, answers=False)
    print("[%d] now %s" % (args.id, show_map(parse_map(args.map))))


async def cmd_enable(engine, args):
    await engine.call(engine.transport, 3, APPLY_ENDPOINT_COMMAND, 2,
                      u32(args.id) + u8(COMMAND_CONNECT_AND_START), answers=False)
    print("[%d] enabled" % args.id)


async def cmd_disable(engine, args):
    await engine.call(engine.transport, 3, APPLY_ENDPOINT_COMMAND, 2,
                      u32(args.id) + u8(COMMAND_STOP_AND_DISCONNECT), answers=False)
    print("[%d] disabled" % args.id)


async def cmd_delete(engine, args):
    await engine.call(engine.transport, 3, DELETE_ENDPOINT, 1, u32(args.id), answers=False)
    print("[%d] deleted" % args.id)


async def cmd_states(engine, args):
    r = await engine.call(engine.anyway, 3, GET_STATES)
    count = r.u16()
    for _ in range(count):
        endpoint_id, fine, flags = r.u32(), r.u8(), r.u16()
        name, identity = r.string(), r.string()
        heard, delay = r.u64(), r.f32()
        print("[%d] %s  %s  flags %d  last heard %s  delay %.1f ms%s" % (
            endpoint_id, name, FINE_NAMES.get(fine, fine).upper() if fine == 3 else FINE_NAMES.get(fine, fine),
            flags, clock(heard) + " UTC" if heard else "never", delay,
            "  identity " + identity if identity else ""))
    if count == 0:
        print("no subscriptions")


async def cmd_counters(engine, args):
    endpoints = await engine.call(engine.transport, 3, GET_ENDPOINTS)
    names = {}
    for _ in range(endpoints.u16()):
        e = read_endpoint(endpoints)
        names[e["id"]] = e["name"]
    r = await engine.call(engine.transport, 3, GET_ENDPOINT_COUNTER_SETS)
    count = r.u16()
    for _ in range(count):
        endpoint_id = r.u32()
        r.blob()                                # the counter set's ID
        counters = []
        for _ in range(r.u16()):
            r.u16()                             # the counter's ID
            value = r.u64()
            r.u64()                             # its initial value
            role = r.string()
            for _ in range(r.u16()):            # its notifiers
                r.u32()
            counters.append("%d %s" % (value, role.lower()))
        print("[%d] %s  %s" % (endpoint_id, names.get(endpoint_id, "?"), ", ".join(counters)))
    if count == 0:
        print("no endpoints")


def read_time(r):
    """An AnywayTime: an OcaTime (negative, seconds, nanoseconds), then its source (0 not set,
    1 PTP-locked TAI, 2 the system clock). Milliseconds since 1970 UTC; 0 when not set."""
    negative, seconds, nanoseconds, source = r.u8(), r.u64(), r.u32(), r.u8()
    if negative or source == 0:
        return 0
    if source == 1:
        seconds -= 37                           # TAI less UTC, since 2017
    return seconds * 1000 + nanoseconds // 1000000


def read_source(r):
    """An AnywaySource: kind, principal, name, via, peer; said as its name, else its peer."""
    kind, _principal, name, _via, peer = r.u8(), r.string(), r.string(), r.u8(), r.string()
    if name:
        return name
    if kind == 0:
        return "engine"
    return peer or "kind %d" % kind


async def cmd_history(engine, args):
    r = await engine.call(engine.anyway, 3, GET_HISTORY, 1, u16(args.count))
    lines = []
    for _ in range(r.u16()):
        r.u64()
        when, who, line, source = read_time(r), r.u32(), r.string(), read_source(r)
        lines.append("%s [%s] %s  (by %s)" % (
            clock(when) if when else "--:--:--", "engine" if who == 0 else who, line, source))
    print("\n".join(reversed(lines)))     # the engine answers newest first


def arguments():
    p = argparse.ArgumentParser(description="Patches a running Anyway Route engine over AES70.")
    p.add_argument("host")
    p.add_argument("--port", type=int, default=65000)
    sub = p.add_subparsers(dest="command", required=True)
    sub.add_parser("list").set_defaults(run=cmd_list)
    a = sub.add_parser("add")
    a.add_argument("name")
    a.add_argument("map", nargs="+", metavar="CHANNEL:OUTPUT")
    a.set_defaults(run=cmd_add)
    m = sub.add_parser("map")
    m.add_argument("id", type=int)
    m.add_argument("map", nargs="+", metavar="CHANNEL:OUTPUT")
    m.set_defaults(run=cmd_map)
    for name, run in (("enable", cmd_enable), ("disable", cmd_disable), ("delete", cmd_delete)):
        s = sub.add_parser(name)
        s.add_argument("id", type=int)
        s.set_defaults(run=run)
    sub.add_parser("states").set_defaults(run=cmd_states)
    sub.add_parser("counters").set_defaults(run=cmd_counters)
    h = sub.add_parser("history")
    h.add_argument("count", type=int, nargs="?", default=20)
    h.set_defaults(run=cmd_history)
    return p.parse_args()


async def main():
    args = arguments()
    engine = Engine(args.host, args.port)
    try:
        await engine.find()
        await args.run(engine, args)
    finally:
        with contextlib.suppress(Exception):
            with contextlib.redirect_stdout(io.StringIO()):
                engine.device.connection.close()


if __name__ == "__main__":
    try:
        asyncio.run(main())
    except Refused as e:
        print("bench.py: %s" % e, file=sys.stderr)
        sys.exit(1)
    # AES70py's connection runs a thread of its own; do not wait for it.
    sys.stdout.flush()
    os._exit(0)
