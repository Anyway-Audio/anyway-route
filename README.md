# Cielo

An open way to patch audio between AES67 devices and have the patch stay put.

AES67 says how audio is carried over a network. It does not say how a receiver is told what to listen to, or that it should remember. In practice that part comes from a closed product. Cielo is the open version of it:

- **An engine** that runs in every endpoint. It holds that endpoint's subscriptions, stores them, and gets each stream back by itself after a power cut, a pulled cable, a readdressed network or a replaced unit, with no controller running.
- **A controller app** (working name Limoncielo) that shows the streams and devices on a network and edits subscriptions.
- **A written definition of the behaviour, with a conformance test,** so that hardware from anyone could implement it.

Control is [AES70](https://www.aes.org/standards/) throughout, using the standard's own stream-connection classes wherever they fit, so any AES70 controller can patch a Cielo engine.

## State

**Nothing here runs yet.** The design is settled and the first build is being planned: an engine that receives, remembers its patch, and is patched over AES70.

Cielo is built on two libraries:

- [Paradiso](https://github.com/TheChaseFiore/paradiso): AES67 in Rust (PTP, RTP, discovery, sound devices).
- [Primo Mobile](https://github.com/TheChaseFiore/primo-mobile): AES70 in Rust.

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
