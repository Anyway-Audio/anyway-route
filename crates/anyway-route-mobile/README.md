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
  PTP.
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
