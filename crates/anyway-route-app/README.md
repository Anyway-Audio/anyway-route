<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Copyright (C) 2026 Chase Fiore -->

# anyway-route-app

The one core of the Anyway apps: iPhone, Mac, Windows and Linux. What is found, watched, shown,
said and asked is decided here, once. A shell draws it and hands presses back; it holds no rule
of its own.

| Shell | How it reaches this crate |
|---|---|
| iPhone | `anyway-route-mobile`: UniFFI declarations only, no logic |
| Desktop | directly, in Rust |

- `src/control.rs`: one live mirror per device over OCP.1 on TCP. Keep-alive is 10 s and
  reconnects back off from 1 s to 30 s. Every engine's DevicesFound is added. A write waits 3 s
  at most.
- `src/known.rs`: the devices a person added, kept on disk. `src/search.rs`: finding engines
  without Bonjour. `src/pairing.rs`: an engine's QR code.
- `src/route_view.rs`: the screens as JSON, from anyway-route-core's `view`.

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
