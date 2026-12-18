# anyway-route-cli

The `anyway-route` program: runs the Anyway Route engine and lists sound devices.

anyway-route-cli is part of [Anyway Route](https://github.com/Anyway-Audio/anyway-route), an open way to patch audio between AES67 devices and have the patch stay put, from [Anyway Audio](https://anyway.audio). It is an alpha release: any release may change how it behaves on the network and over AES70.

Install with `cargo install anyway-route-cli --version 0.1.0-alpha.1` (a pre-release needs the version spelled out). On Linux it needs the ALSA development files to build. `anyway-route devices` lists sound devices; `anyway-route run --interface <address>` runs the engine.

Licensed under AGPL-3.0-or-later; commercial licences are available (see [COMMERCIAL.md](https://github.com/Anyway-Audio/anyway-route/blob/main/COMMERCIAL.md)). The project README, the AES70 face and the patch file are documented in the repository.
