<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Copyright (C) 2026 Chase Fiore -->

# anyway-route-app

The one core of the Anyway apps: iPhone, Mac, Windows and Linux. What is found, watched, shown,
said and asked is decided here, once. A shell draws it and hands presses back; it holds no rule
of its own.

| Shell | How it reaches this crate |
|---|---|
| iPhone | `anyway-route-mobile`: UniFFI declarations only, no logic |
| Desktop | directly, in Rust: feature `desktop` |

- `src/control.rs`: one live mirror per device over OCP.1 on TCP. Keep-alive is 10 s and
  reconnects back off from 1 s to 30 s. Every engine's DevicesFound is added. A write is
  planned from the engine's endpoints as they are at its turn. An engine has 3 s for each answer
  to it, 10 s for a large one that is coming in. A change without an answer ends its connection at once
  (`src/line.rs`), so that it is not made later by itself.
- `src/talk.rs`: whether a device that is connected answers, and when it is asked, so that what is
  shown of one that does not is said to be old.
- `src/known.rs`: the devices a person added, kept on disk. `src/search.rs`: finding engines
  without Bonjour. `src/pairing.rs`: an engine's QR code.
- `src/route_view.rs`: the screens as JSON, from anyway-route-core's `view`.

- `src/watch.rs`: what is told and when: lost, back, needs attention, and what keeps it from
  being a flood. `src/history.rs`: what was seen, on disk, within a size limit, whole after a stop
  in the middle of a write. `src/awake.rs`: when nothing was watched. `src/words.rs`: the texts,
  and names and texts from the network made fit to show. `src/links.rs`: which links on an engine's
  page open in the browser, and which are asked about. `src/page_life.rs`: what a window says
  while an engine's page is not in it, and when one that stopped is loaded again.
  For every app; the phone does not use them yet.

Feature `desktop` adds `desktop::App`, the desktop app's one object. Its folder is read and written
by a thread of its own (`src/desktop/disk.rs`): a disk that hangs keeps no alert back.
`src/desktop/tests/random.rs` holds it to what a person must be told, in a made-up world in which
engines come, go, move, are cloned and renamed; more of it with
`ANYWAY_RANDOM=2000 cargo test --release -p anyway-route-app --features desktop whatever_happens`.
Try the app in a terminal:

```
cargo run -p anyway-route-app --features desktop --example desktop
```

What a renderer must do itself is in [docs/design/renderers.md](../../docs/design/renderers.md).

## What watching costs

Measured 2026-12-25 with `examples/load.rs`, a release build on a laptop (x86-64, Linux), on
loopback: 20 simulated engines that list 1,000 devices between them (255 each, half of them
Dante), none of which answers. The app's process alone:

| | Processor, of one core | Memory |
|---|---:|---:|
| Nothing changes | 1.1 % | 11 MB |
| Every engine's list changes every second | 15 % | 13 MB |
| All engines gone | under 1 % | 13 MB |

All 20 were watched 0.2 s after the start. An app's window comes on top of this.

Two engines in a network of their own (Linux, network namespaces): both found by DNS-SD in under
a second; a cable pulled was shown after 5 s and told after 9 s.

Feature `listen` (off by default; the phone turns it on) adds listening on this device:

- `src/phone.rs`: the phone's one object, `MobileCore`.
- `src/listen.rs`: Route's engine plays into the sound output, packet-timed, with no PTP,
  starting 250 ms behind the stream beyond the output's own delay (`START_ALLOWANCE_MS`),
  since a phone is on Wi-Fi; stalls raise it further, as on any receiver.
- `src/phone_send.rs`: a stream an Anyway engine sends is asked of that engine as a send to the
  phone's own address (Route docs/aes70.md, "A send to a phone"), so a Wi-Fi that keeps
  multicast off the air does not stop it. It lasts as long as the phone's session with the
  engine, and is ended when the listening stops.
- `src/streams.rs`: streams from SAP and from every engine's StreamsSeen.

Without the feature there is no audio engine and no sound output among its dependencies.
`scripts/check-app-core.sh` holds that, that no shell's toolkit is among them, and that the phone
has no PTP, from the dependency tree.
