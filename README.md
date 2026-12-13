# Cielo

An open way to patch audio between AES67 devices and have the patch stay put.

AES67 says how audio is carried over a network. It does not say how a receiver is told what to listen to, or that it should remember. In practice that part comes from a closed product. Cielo is the open version of it:

- **An engine** that runs in every endpoint. It holds that endpoint's subscriptions, stores them, and gets each stream back by itself after a power cut, a pulled cable or a readdressed network, with no controller running. Following a stream to a replaced unit, by the sender's identity, is designed but not yet live: today the engine follows a stream by its name, and a replacement that announces the same name is taken.
- **A controller app** (working name Limoncielo) that shows the streams and devices on a network and edits subscriptions.
- **A written definition of the behaviour, with a conformance test,** so that hardware from anyone could implement it.

Control is [AES70](https://www.aes.org/standards/) throughout, using the standard's own stream-connection classes wherever they fit, so any AES70 controller can patch a Cielo engine.

## State

**The engine runs; the controller app does not exist yet.** The program `cielo` receives AES67 streams, plays them on one sound device, is patched over AES70, remembers the patch in a file and gets each stream back by itself after a restart. What it does not do yet:

- It only receives. It does not send streams.
- A subscription can store a second (redundant) path, but only the first is played.
- It runs on macOS and Linux (its core builds on Windows, iOS and Android too, but the program has not been run there).
- Some AES70 details are Cielo's own choices and may change (see [docs/aes70.md](docs/aes70.md), "Provisional").
- Its author has run it against one hardware sender on a small network, for an hour at the longest ([docs/hardware-test-results.md](docs/hardware-test-results.md)), not yet on a larger network or for long.

**Trust: nothing on the network is checked.** There is no login, so anyone on the network can patch the engine over AES70. Announcements and audio are not checked either: anyone on the network can announce a stream and send one. The engine does not move a stream it is receiving to a second source that announces the same name (it says there is a conflict), but while the real sender is silent, a source announcing its name is followed. Run it only on a network you trust.

### Try it

Building needs the Rust toolchain.

```sh
cargo build --release -p cielo-cli        # makes target/release/cielo

cielo devices                             # the output devices
cielo run --interface <interface address> [--device <part of its name>] [--patch <file>]
```

`cielo run` names the outputs of a new patch from the sound device ("Out 1", "Out 2", ...), says where its patch file is and where AES70 listens (port 65000 unless `--port` says otherwise), and prints each line of its history as it happens, until Ctrl-C. Add `--dns-server <ip:port> --dns-domain <domain>` to find streams without multicast. The patch file is described in [docs/patch-file.md](docs/patch-file.md).

Any AES70 controller can patch it. `scripts/bench.py` does it from a terminal with AES70py, a Python AES70 controller library (Python 3.12 or newer; the `promise` package; `AES70PY` may name a source tree):

```sh
scripts/bench.py <interface address> list
scripts/bench.py <interface address> add "Stage box" 1:1 2:2     # stream channel : output
scripts/bench.py <interface address> states
scripts/bench.py <interface address> counters    # received, lost, dropouts
scripts/bench.py <interface address> history 20
```

`map`, `enable`, `disable` and `delete` take a subscription's number. Stop the sender and the line `[1] missing` appears within a few seconds; start it and the stream is back. Restart `cielo run` and it plays again with no further command.

Cielo is built on two libraries:

- [Paradiso](https://github.com/TheChaseFiore/paradiso): AES67 in Rust (PTP, RTP, discovery, sound devices).
- [Primo Mobile](https://github.com/TheChaseFiore/primo-mobile): AES70 in Rust.

The designs the project is built from are in [docs/design](docs/design): the whole (engine, controller, written definition) and the engine's first build. What that build decided and left open is in [docs/engine-receive-open-items.md](docs/engine-receive-open-items.md).

## What it will and will not do

- It will route audio between endpoints that run the engine, and receive from any AES67 sender, Dante devices in AES67 mode included.
- It will not control Dante devices: pointing a Dante receiver at a stream still needs Dante Controller.
- It is not a replacement for an installed Dante system. It is a way to add open endpoints beside one.

## Licence

Copyright (c) 2026 Chase Fiore and the Cielo contributors.

This project is licensed under the Mozilla Public License, version 2.0; the
text is in [LICENSE](LICENSE). In short, and not as a replacement for the
licence: you may use it in any product, open or closed; if you change the
files of this project, you publish those changes under the same licence; and
a product that ships it tells its users so and where to get the source.

Why this licence: Cielo exists so that patching audio between devices does not
belong to one company. The MPL lets any manufacturer build the engine into a
product and keep its own code closed, while the engine, and every improvement
made to it, stays available to everyone.

The written definition of the behaviour and its conformance test, when they
exist, will be free for anyone to implement.

Contributions are accepted under the same licence; see
[CONTRIBUTING.md](CONTRIBUTING.md).
