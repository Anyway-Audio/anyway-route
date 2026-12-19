# The routing page

A web page, served by the engine, that shows every source and every player on the network and connects them: sources (the streams the engines see announced, and each engine's own send of its inputs) on the left, players (Anyway Route engines, playing on their outputs 1 and 2) on the right, and a line from each source to every player it feeds. It is plain HTML, CSS and one JavaScript module beside [anyway-control-web](https://github.com/Anyway-Audio/anyway-control)'s WebAssembly module; it loads nothing from the internet and works over plain HTTP.

The page is built into the program: `anyway-route run` serves it on port 8080 of the `--interface` address, and prints its link at start, by the computer's name and by address, after the device core's WebSocket listener (port 65001, or `--ws-port <port>`), which the page and any other controller reach every engine on:

```
AES70 over WebSocket: ws://192.0.2.10:65001/ (the device core's, for every controller)
web: http://<computer name>.local:8080/ (the routing page, by this computer's name)
web: http://192.0.2.10:8080/ (the routing page by address; AES70 over WebSocket at ws://192.0.2.10:8080/)
```

`--web <port>` serves it on another port, `--no-web` not at all. When port 8080 is taken (and `--web` did not ask for it), the engine says so and goes on without the page; a port asked for with `--web` that is taken stops it, as the AES70 port does. The name form works where the computer answers to its name by multicast DNS (see "Opening the page by name" below).

**The page in the program is checked in.** Building the WebAssembly module needs the `wasm32-unknown-unknown` target and the `wasm-bindgen` command-line tool, which `cargo install` cannot run, so the built page is kept in `tools/anyway-route-cli/page` and included in the binary (`include_bytes!`). CI builds it again from the source (`scripts/page.sh --check`) and fails when one byte differs. The build is reproducible: a pinned toolchain (the workspace's rust-version, 1.88), the `wasm-bindgen` CLI of the version in `Cargo.lock`, source paths remapped, and `gzip -n`. After a change to `page/` or to the module's crates, build it again and commit it:

```sh
rustup toolchain install 1.88 --profile minimal --target wasm32-unknown-unknown
cargo install --locked wasm-bindgen-cli --version <the wasm-bindgen version in Cargo.lock>
scripts/page.sh --embed                          # writes tools/anyway-route-cli/page
scripts/page.sh --check                          # what CI runs
```

`scripts/page.sh [DIR]` builds it into a folder instead (by default `target/page`), and `--page <dir>` serves a folder in place of the page built in: `anyway-route run --interface <interface address> --page target/page`.

## Opening the page by name

Two names reach the page besides the address:

- **`http://<computer name>.local:8080/`**, printed at start. The computer's own multicast DNS responder answers for that name (Avahi on Linux, mDNSResponder on macOS, Windows' own), not the engine: on a computer without one, use the address.
- **`http://anyway.local:8080/`**, which always reaches some engine. Each engine that serves its page on port 8080 of one address stands (it announces an `_http._tcp` service with `anyway-route=1`), and one of them also answers as `anyway.local`: the one whose name is lowest, once it has been so for 3 s, and only while no other engine says it holds the name. The holder keeps it when a lower engine comes, so the name does not move back and forth; it moves when the holder stops (its goodbye: the next claims about 5 s later, 5.6 s measured) or vanishes (its records expire within 2 minutes). The claim follows multicast DNS's rules: the name is probed before it is answered and a conflict gives it up (RFC 6762 §8, §9). The engine says `answers as anyway.local too` in its history when it holds it. The rule is in [docs/aes70.md](aes70.md), "anyway.local" (provisional).

Which devices find `.local` names (the computer's and `anyway.local`):

| Device | `.local` names | Checked |
|---|---|---|
| Linux with Avahi and nss-mdns (`mdns4_minimal` in `/etc/nsswitch.conf`; Fedora and Ubuntu desktops have both) | yes | Fedora 45: `getent hosts anyway.local`, `curl http://anyway.local:8080/` |
| Linux without nss-mdns | no: use the address | not checked |
| macOS, iOS, iPadOS (Bonjour) | yes | not checked here (unverified) |
| Windows 10 and 11 (the system's own multicast DNS resolver) | yes, in browsers | not checked here (unverified) |
| Android 12 and later | reported to, in the system resolver | not checked (unverified) |
| Android 11 and earlier | no: use the address | not checked (unverified) |

Open `http://<interface address>:8080/` in a browser on a laptop or a phone on the same network (the engine lets in peers from its own subnet only). Any engine's address gives the whole network: the page opens a live connection to the engine that served it (at `ws://` and the page's own address) and to each device that engine finds by DNS-SD, at the device core's WebSocket listener each one announces (port 65001 on an engine). That listener lets in any page of the local network: a page whose origin is `http://` and a loopback, private or link-local address or a `.local` name, on any port; a page from off the network (a web site's) is refused, and so is any `https` page. It keeps out web sites opened in a browser on the network, not a host on the network, nor a router's or a printer's page on it; DNS-SD is not authenticated, so a host that announces itself as a device is opened too (see [docs/aes70.md](aes70.md), "Connecting"). The page's own listener on 8080 lets in only the engine's own page and those it lists. Where DNS-SD does not reach, name more engines in the address: `http://<address>:8080/?engine=ws://<other address>:65001/` (its `--ws-port`; repeat `engine=` for each). The page opens only devices on the local network, as the engines let in only pages from it: a loopback, private (10/8, 172.16/12, 192.168/16, IPv6 fc00::/7) or link-local (169.254/16, fe80::/10) address, or a `.local` name. Any other, named in the address or announced on the network, is not opened, and the page says so. It opens each device once by its device ID, never the engine that served it twice, at most 64 devices, and says how many more it did not; it asks each for a 10 s AES70 keep-alive. Every device with the role `Anyway Device` is a player (and a source of its sends); a device without it is listed by name and not used. A device with `Anyway Device` and no `Anyway Engine` (one that is not an engine) shows no health rows, alerts, events or streams seen.

- **Connect:** tap a source, then the player that should play it (with a mouse, dragging the source onto the player also works). The player then plays that source on its outputs 1 and 2, in place of what it played there. The page changes only the subscriptions on those outputs: one that plays on no output at all (one just made with `anyway-route add`, before its `map`, say) is left alone, whoever made it, since the engine does not record who made a subscription. The player says how many it has ("2 subscriptions here play on no output"), with a Remove button that asks first and removes those only. A change waits until the engine says what it did; if it has not within 1.5 s, a tap made meanwhile is not carried out ("still waiting for the engine ...; tap again"). Sources and players are stereo pairs only (channels 1 and 2) in this version; a mono source is shown and cannot be chosen.
- **Disconnect:** tap the line (or the player's Disconnect button: one per source it plays); the page asks before it removes it.
- **Keyboard:** Tab to a source and press Enter, then to a player and press Enter; Escape forgets the source chosen.
- **Each player says what it is doing,** in words, a mark and a colour, and its line's dash: playing (and what); playing with dropouts, with the count beside it ("Playing with dropouts · 12 in the last minute") and each counter in words below ("4 resyncs, 8 packets lost, 10 gaps played"), when the counts of the subscription's endpoint (the standard counter set: lost, late, gaps played, resyncs; read every 2 s while it receives) rose in the last 2 s by a resync, ten gaps played, or ten packets lost or too late together, and while the last minute held a resync (so it does not flicker; the rule is `DROPOUT_RULE` in `page/page.mjs`). The minute's counts are added up read by read, so a counter reset loses only its own interval; no sound arriving (connected, with the engine's reason: the stream is not seen on the network, a format it cannot play, no sound device, ...), silent (nothing connected), or state unknown (the page cannot reach that engine; its lines are drawn dotted, never as playing).
- **Each computer's clock:** whether it leads or follows PTP, who it follows, its offset and jitter, its steadiness and whether it timestamps in hardware or software; what its engine does not know says "unknown".
- Not yet: a level meter (the player reports no level yet), single-channel patching, starting a source from the page.

Tests: `node --test page/tests/*.test.mjs` (Node 18 or later; CI runs Node 22) tests how the page reads the engines' answers and what it shows and does from them, and how it keeps them (answers and changes in the order they come, one change at a time per player). The page reads the device core's numbers from `page/numbers.json`, a copy of anyway-control-face's `numbers.json`: `page/tests/numbers.test.mjs` fails if the page's member tables drift from it, and the Rust test `crates/anyway-route-core/tests/numbers.rs` fails if the copy differs from the register of the face the engine is built with. `page/tests/e2e.mjs` runs three engines on loopback, serves the page from one, drives it in a headless Chrome or Firefox (taps, a drag, touch, the keyboard, a line tapped, a stream with dropouts) and checks every change in the engines' AES70 state; see its first lines for how to run it.

