<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Copyright (C) 2026 Chase Fiore -->

# anyway-route-mobile

The Rust core of the Anyway Audio iPhone app, for Swift through UniFFI 0.33.0 (proc-macros, no
UDL). The surface is the agreed one in aes-coordination
`notes/mobile/2026-12-20-ios-core-api.md`: one object, `MobileCore`.

- `src/model.rs`: the routing model. It takes the mirrors and gives rows and picks. A pick gives
  the same AES70 calls the routing page (`page/page.mjs`) makes for the same click. Its tests
  port the page's cases.
- `src/control.rs`: one live mirror per device over OCP.1 on TCP. Keep-alive is 10 s and
  reconnects back off from 1 s to 30 s. Every engine's DevicesFound is added. A write waits 3 s
  at most.
- `src/listen.rs`: Route's engine plays one stream into the sound output, packet-timed, with no
  PTP, starting 250 ms behind the stream beyond the output's own delay (`START_ALLOWANCE_MS`),
  since a phone is on Wi-Fi; stalls raise it further, as on any receiver.
- `src/phone_send.rs`: a stream an Anyway engine sends is asked of that engine as a send to the
  phone's own address (Route docs/aes70.md, "A send to a phone"), so a Wi-Fi that keeps
  multicast off the air does not stop it. It lasts as long as the phone's session with the
  engine, and is ended when the listening stops. Its tests against an engine are ignored until
  the engine's side is merged: `cargo test -p anyway-route-mobile --test control -- --ignored
  phone` against it.
- `src/streams.rs`: streams from SAP and from every engine's StreamsSeen.

## Swift bindings

```
cargo build -p anyway-route-mobile
cargo run -p anyway-route-mobile --features bindgen --bin uniffi-bindgen-swift -- \
  target/debug/libanyway_route_mobile.dylib out --swift-sources --headers --modulemap \
  --module-name anyway_route_mobileFFI --modulemap-filename module.modulemap
```

`tests/bindings.rs` generates them on every test run and checks the surface. Where `swiftc` is
installed, it also type-checks them.

## Linking into an app

The static library needs these on the target that links it (the iOS app's
`AnywayRouteMobile` framework, `apps/ios/project.yml`): `-framework AudioToolbox -framework
AVFoundation -framework CoreAudio` (cpal's iOS output), `-framework SystemConfiguration` and
`-lresolv`.

## What comes from the core, not the app

Names as shown (`display_name`: the whole name, or "(no name)" when blank; a screen too
narrow for it cuts it as it draws it), the order of devices and streams, the labels of feed
options, refusals in words, and the listen rules (`listen_first`, `listen_add`,
`listen_remove_second`, `listen_is_dual_mono`: one channel in both outputs until a second is
chosen, then stereo). Every controller shares these through anyway-route-core's `view`, so a
change to one reaches the phone, the desktop and the routing page.

`CoreConfig.interface` names the interface SAP is heard and streams are received on, by address
or by name; none gives the phone's own choice (Wi-Fi when it is up).
