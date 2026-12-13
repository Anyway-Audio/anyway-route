# Cielo

An open way to patch audio between AES67 devices and have the patch stay put.

AES67 says how audio is carried over a network. It does not say how a receiver is told what to listen to, or that it should remember. In practice that part comes from a closed product. Cielo is the open version of it:

- **An engine** that runs in every endpoint. It holds that endpoint's subscriptions, stores them, and gets each stream back by itself after a power cut, a pulled cable, a readdressed network or a replaced unit, with no controller running.
- **A controller app** (working name Limoncielo) that shows the streams and devices on a network and edits subscriptions.
- **A written definition of the behaviour, with a conformance test,** so that hardware from anyone could implement it.

Control is [AES70](https://www.aes.org/standards/) throughout, using the standard's own stream-connection classes wherever they fit, so any AES70 controller can patch a Cielo engine.

## State

**The engine runs; the controller app does not exist yet.** The program `cielo` receives AES67 streams, plays them on one sound device, is patched over AES70, remembers the patch in a file and gets each stream back by itself after a restart. What it does not do yet:

- It only receives. It does not send streams.
- A subscription can store a second (redundant) path, but only the first is played.
- It runs on macOS and Linux (its core builds on Windows, iOS and Android too, but the program has not been run there).
- Some AES70 details are Cielo's own choices and may change (see [docs/aes70.md](docs/aes70.md), "Provisional").
- Its author has run it on one machine with a test stream, not yet on hardware or on a larger network.

**No login: anyone on the network can patch.** Run it only on a network you trust.

### Try it

Building needs the Rust toolchain and, until Paradiso's next release, a local checkout of Paradiso beside this repository (the Cargo patch that points at it is not committed).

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
scripts/bench.py <interface address> history 20
```

`map`, `enable`, `disable` and `delete` take a subscription's number. Stop the sender and the line `[1] missing` appears within a few seconds; start it and the stream is back. Restart `cielo run` and it plays again with no further command.

Cielo is built on two libraries:

- [Paradiso](https://github.com/TheChaseFiore/paradiso): AES67 in Rust (PTP, RTP, discovery, sound devices).
- [Primo Mobile](https://github.com/TheChaseFiore/primo-mobile): AES70 in Rust.

## What it will and will not do

- It will route audio between endpoints that run the engine, and receive from any AES67 sender, Dante devices in AES67 mode included.
- It will not control Dante devices: pointing a Dante receiver at a stream still needs Dante Controller.
- It is not a replacement for an installed Dante system. It is a way to add open endpoints beside one.

## Licence

MIT or Apache-2.0, at your option.
