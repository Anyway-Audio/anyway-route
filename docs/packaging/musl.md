# The static musl program (Alpine, containers, small boards)

## The archives

Each release after 0.1.0-alpha.3 has `anyway-route-<version>-x86_64-unknown-linux-musl.tar.gz`
and `anyway-route-<version>-aarch64-unknown-linux-musl.tar.gz`: the program for a headless
engine, linked statically against musl, so it runs on any 64-bit Linux of its processor with
no library installed at all: Alpine, a `FROM scratch` or distroless container, a small board's
minimal system. Built by the release workflow (job "Build ...-musl") in Alpine 3.23 with
[`packaging/musl/build-musl.sh`](../../packaging/musl/build-musl.sh), packed as the other
archives (the program, LICENSE, README, CHANGELOG, the notices, `dist/`).

- **No `pipewire` feature**: no virtual sound card. `--card null` (the engine receives,
  sends and serves its page; nothing on the machine hears it) or `--card device`.
- **alsa-lib built in**, 1.2.16.1 (made static in the job, from alsa-project.org, checked by
  sha256; Alpine has no static alsa-lib), so `--card device` reaches ALSA's devices. alsa-lib
  reads its configuration from `/usr/share/alsa` at run time (Alpine: `apk add alsa-lib`
  puts it there); a static program loads no ALSA plugins, so a device is opened through
  alsa-lib's built-in ones (`hw`, `plughw`, `dmix`), not PipeWire's or PulseAudio's.
  alsa-lib is LGPL-2.1-or-later: its licence is at the end of `THIRD-PARTY-NOTICES.txt`;
  the program's source, from which it can be built again with another alsa-lib, is the
  address it prints.
- **Stripped** (the gnu archives are not): for a board's storage.

**Size** (stripped, as in the archive): **9,832,616 bytes on x86_64, 8,656,440 bytes on
aarch64** (0.1.0-alpha.3's source, the release workflow's dry run, Rust stable). Before
stripping, about 12.4 MB on x86_64; the x86_64 `.tar.gz` is about 4.4 MB. Each release run
prints both architectures' sizes in its job summary.

`scripts/install.sh` picks the musl archive on a musl system (Alpine: musl's loader
`/lib/ld-musl-*.so.1`, or `ldd` saying musl), with `--card null` unless another is asked
for. Alpine has no systemd: it installs the program and says how to start it; an OpenRC
service is not part of the release yet.

    curl -fsSL https://raw.githubusercontent.com/Anyway-Audio/anyway-route/main/scripts/install.sh | sh

PTP's ports 319 and 320 and real-time priority need the capabilities (`apk add
libcap-utils`, then `setcap cap_net_bind_service,cap_sys_nice+ep` on the program), or root,
or, in a container, `--cap-add NET_BIND_SERVICE --cap-add SYS_NICE`.

## anyway-stream and musl

anyway-stream 0.1.0-beta.5 (the Stream engine's crate, from crates.io) does not build for
musl: `realtime.rs` makes a `libc::sched_param` naming only `sched_priority`, and musl's has
four more fields. Until a release of anyway-stream fixes it (`let mut param: libc::sched_param
= std::mem::zeroed(); param.sched_priority = 50;`), `build-musl.sh` builds with a copy of its
source with that line changed, and says so (a warning in the job). The copy is made only
while the line is there, so the next anyway-stream release that fixes it ends it; the
`Cargo.lock` is put back after the build.

## Tested

- In a clean Alpine 3.23 container (no alsa-lib, no glibc compatibility, no systemd),
  x86_64, the program built from 0.1.0-alpha.2's source: `install.sh` from a release folder
  picked the `-musl` archive, checked it against `SHA256SUMS`, installed it and chose
  `--card null`; `--version`; `run --card null --interface 127.0.0.1 --no-announce` started,
  served the routing page on 127.0.0.1:8080, and ended cleanly on SIGINT;
  `install.sh --uninstall` removed it
  ([`packaging/musl/test-musl.sh`](../../packaging/musl/test-musl.sh)).
- On every release run and each pull request that changes the packaging (release.yml, jobs
  "Alpine ..."): the same, on x86-64 and arm64.
- Not tested: `--card device` on a real ALSA device, a real board, PTP with the capabilities.
