#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
"""How long sound takes from one engine's input to another's output, measured through the cables.

One sound card plays the same clicks on two outputs and records two inputs:

    card Out 1 ---------------------------------------------> card In 1   (straight back)
    card Out 2 -> engine A's input ~ network ~ engine B's output -> card In 2   (the path)

or, where the card is engine A's input too (PipeWire shares it), with two cables:

    card Out 1 -> card In 1, which engine A sends ~ network ~ engine B's output -> card In 2

The delay is how much later a click comes at In 2 than at In 1, both in one recording. The card's own
delay is in both and falls out, and no two clocks are compared. What is measured is from connector to
connector: the converters of A's input and B's output are in it.

    measure-latency.py --device plughw:CARD=USB,DEV=0 [--seconds 60] [--keep run.wav]
    measure-latency.py --play NODE --record NODE      the same through PipeWire: its nodes' names
                                                      (`pw-cli ls Node`)
    measure-latency.py --file run.wav        reads a recording again
    measure-latency.py --self-test           on made-up recordings; needs no sound card

First with a cable from Out 2 straight to In 2: it has to say 0.00 ms. Linux (alsa-utils, or
PipeWire's tools), numpy.
Turn loudspeakers off: the clicks are at -12 dBFS.
"""

import argparse
import json
import signal
import subprocess
import sys
import tempfile
import time
import wave
from pathlib import Path

import numpy as np

RATE = 48_000
# One click: a sweep of 5 ms, which stands out of noise and has one sharp place of its own.
SWEEP_S = 0.005
# The longest delay told, and the shortest time between two clicks: a click is never taken for the
# one before it.
MOST_S = 0.4
EVERY_S = 0.5
# How far a click has to stand out: of the rest of its half second (in sizes of the noise there),
# and of the loudest click of its channel.
STANDS_OUT = 8.0
OF_LOUDEST = 0.25


def sweep():
    t = np.arange(int(SWEEP_S * RATE)) / RATE
    f0, f1 = 500.0, 12_000.0
    s = np.sin(2 * np.pi * (f0 * t + (f1 - f0) * t * t / (2 * SWEEP_S)))
    return s * np.hanning(len(s))


def clicks(seconds):
    """What is played: the times between the clicks differ, as nothing in the path is to fall in
    step with them (blocks, packets)."""
    x = np.zeros(int(seconds * RATE))
    at, rng, s = int(0.5 * RATE), np.random.default_rng(1), sweep()
    while at + int(EVERY_S * RATE) < len(x):
        x[at : at + len(s)] += 0.25 * s
        at += int((EVERY_S + 0.1 * rng.random()) * RATE)
    return x


def matched(x):
    """How much of the click is in `x` at each sample."""
    s = sweep()
    n = 1 << int(np.ceil(np.log2(len(x) + len(s))))
    y = np.fft.irfft(np.fft.rfft(x, n) * np.conj(np.fft.rfft(s, n)), n)
    return y[: len(x)] / np.sum(s * s)


def place(y, i):
    """The top at `i`, between the samples."""
    if not 0 < i < len(y) - 1:
        return float(i)
    a, b, c = (abs(y[k]) for k in (i - 1, i, i + 1))
    d = a - 2 * b + c
    return i + (0.5 * (a - c) / d if d else 0.0)


def tops(y, loudest):
    """The clicks in a channel: (place, height)."""
    out, i, step = [], 0, int(EVERY_S * RATE * 0.9)
    level = np.abs(y)
    while i < len(y):
        over = np.nonzero(level[i:] >= OF_LOUDEST * loudest)[0]
        if not len(over):
            break
        i += int(over[0])
        near = level[i : i + int(2 * SWEEP_S * RATE)]
        k = i + int(np.argmax(near))
        out.append((place(y, k), float(y[k])))
        i = k + step
    return out


def measure(x):
    """`x`: two channels. The delays in ms, and what stands against them."""
    straight, path = matched(x[:, 0]), matched(x[:, 1])
    loudest = float(np.max(np.abs(straight)))
    if loudest < 0.001:
        raise SystemExit("no click at In 1: is the cable from Out 1 there, and the input up?")
    window = int(MOST_S * RATE)
    delays, heights, lost = [], [], 0
    for at, _ in tops(straight, loudest):
        first = int(at) - 2
        if first < 0 or first + window > len(path):
            continue
        part = path[first : first + window]
        k = int(np.argmax(np.abs(part)))
        noise = float(np.median(np.abs(part))) / 0.6745
        if abs(part[k]) < max(STANDS_OUT * noise, 1e-4):
            lost += 1
            continue
        delays.append((first + place(path, first + k) - first - at) * 1000 / RATE)
        heights.append(float(part[k]))
    # A click far weaker than the others is an echo or crosstalk where the click itself is lost.
    if heights:
        least = OF_LOUDEST * float(np.median(np.abs(heights)))
        good = [abs(h) >= least for h in heights]
        lost += good.count(False)
        delays = [d for d, g in zip(delays, good) if g]
        heights = [h for h, g in zip(heights, good) if g]
    return np.array(delays), np.array(heights), lost


def report(x):
    delays, heights, lost = measure(x)
    n = len(delays)
    if n == 0:
        raise SystemExit(f"none of {lost} clicks came back at In 2: is the route on?")
    out = {
        "clicks": n + lost,
        "lost": lost,
        "median_ms": round(float(np.median(delays)), 3),
        "least_ms": round(float(delays.min()), 3),
        "most_ms": round(float(delays.max()), 3),
        "first_to_last_ms": round(float(np.mean(delays[-5:]) - np.mean(delays[:5])), 3),
        "level_db": round(20 * float(np.log10(np.median(np.abs(heights)) / 0.25)), 1),
        "turned_over": bool(np.median(heights) < 0),
    }
    print(f"{out['median_ms']:.2f} ms  (least {out['least_ms']:.2f}, most {out['most_ms']:.2f})")
    print(f"{n} of {n + lost} clicks came back, {out['first_to_last_ms']:+.2f} ms from first to last")
    print(json.dumps(out))
    return out


def write(path, x):
    with wave.open(str(path), "wb") as w:
        w.setnchannels(x.shape[1])
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes((np.clip(x, -1, 1) * 32767).astype("<i2").tobytes())


def read(path):
    with wave.open(str(path), "rb") as w:
        if (w.getnchannels(), w.getsampwidth(), w.getframerate()) != (2, 2, RATE):
            raise SystemExit("not a recording of two channels, 16 bits, 48 kHz")
        x = np.frombuffer(w.readframes(w.getnframes()), "<i2")
    return x.reshape(-1, 2) / 32768


def run(play, record, seconds, keep):
    with tempfile.TemporaryDirectory() as d:
        played, recorded = Path(d) / "played.wav", Path(d) / "recorded.wav"
        one = clicks(seconds)
        write(played, np.stack([one, one], axis=1))
        rec = subprocess.Popen([*record, str(recorded)])
        time.sleep(0.5)
        try:
            made = subprocess.run([*play, str(played)]).returncode == 0
            time.sleep(0.5)
            there = rec.poll() is None
        finally:
            # It ends its file on this, as on Ctrl-C.
            rec.send_signal(signal.SIGINT)
            rec.wait()
        if not made:
            raise SystemExit("the clicks could not be played")
        if not there or not recorded.exists():
            raise SystemExit("nothing could be recorded")
        x = read(recorded)
        if keep:
            write(keep, x)
    return x


def shifted(x, samples):
    """`x`, later by `samples`, a fraction too."""
    n = 1 << int(np.ceil(np.log2(len(x) + 48_000)))
    f = np.fft.rfftfreq(n)
    return np.fft.irfft(np.fft.rfft(x, n) * np.exp(-2j * np.pi * f * samples), n)[: len(x)]


def self_test():
    rng, one = np.random.default_rng(2), clicks(20)
    base = shifted(one, 777.3)  # the card's own delay, in both
    noise = lambda level: level * rng.standard_normal(len(one))
    say = lambda a, b: np.stack([a, b], axis=1)
    bad = []

    def ck(name, ok):
        print("ok  " if ok else "FAIL", name)
        bad.extend([] if ok else [name])

    for ms in (0.0, 1.0, 26.37, 51.0, 210.5):
        d, _, lost = measure(say(base + noise(1e-4), 0.5 * shifted(base, ms * 48) + noise(1e-3)))
        ck(f"{ms} ms is told to 0.01 ms", lost == 0 and len(d) > 30 and np.abs(d - ms).max() < 0.01)
    d, h, _ = measure(say(base, -0.05 * shifted(base, 480) + noise(2e-3)))
    ck("a quiet path, turned over, in noise", np.abs(d - 10).max() < 0.03 and np.median(h) < 0)
    # The path grows by 2 ms half way.
    half = len(one) // 2
    grown = np.concatenate([shifted(base, 960)[:half], shifted(base, 1056)[half:]])
    d, _, _ = measure(say(base, grown + noise(1e-4)))
    ck("a path that grows is not averaged", abs(d.min() - 20) < 0.01 and abs(d.max() - 22) < 0.01)
    # Four clicks lost, with crosstalk of the straight click at -50 dB in their place.
    path = shifted(base, 1200)
    at = [int(a) for a, _ in tops(matched(base), 0.25)]
    for a in at[3:7]:
        path[a : a + 24_000] = 0
    d, _, lost = measure(say(base + noise(1e-5), path + 0.003 * base + noise(1e-5)))
    ck("lost clicks are counted, crosstalk is none", lost == 4 and np.abs(d - 25).max() < 0.01)
    d, _, lost = measure(say(base + noise(1e-4), noise(1e-3)))
    ck("no route: nothing is told", len(d) == 0 and lost > 30)
    with tempfile.TemporaryDirectory() as t:
        write(Path(t) / "x.wav", say(base, shifted(base, 1440)))
        ck("a file is read again", abs(report(read(Path(t) / "x.wav"))["median_ms"] - 30) < 0.01)
    return 1 if bad else 0


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    p.add_argument("--device", help="the measuring card, as `aplay -L` lists it (plughw:CARD=...)")
    p.add_argument("--play", metavar="NODE", help="PipeWire's node to play on")
    p.add_argument("--record", metavar="NODE", help="PipeWire's node to record from")
    p.add_argument("--seconds", type=float, default=60)
    p.add_argument("--keep", help="keep the recording here")
    p.add_argument("--file", help="read a recording again")
    p.add_argument("--self-test", action="store_true")
    a = p.parse_args()
    if a.self_test:
        return self_test()
    if a.file:
        report(read(a.file))
    elif a.device:
        how = ["-q", "-D", a.device, "-f", "S16_LE", "-r", str(RATE), "-c", "2"]
        report(run(["aplay", "-q", "-D", a.device], ["arecord", *how], a.seconds, a.keep))
    elif a.play and a.record:
        how = ["--rate", str(RATE), "--channels", "2", "--format", "s16"]
        record = ["pw-record", "--target", a.record, *how]
        report(run(["pw-play", "--target", a.play], record, a.seconds, a.keep))
    else:
        p.error("--device, --play with --record, --file or --self-test")
    return 0


if __name__ == "__main__":
    sys.exit(main())
