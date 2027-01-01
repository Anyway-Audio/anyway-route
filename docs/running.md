# Running the engine

Building and running `anyway-route`, and patching it from a terminal. The [README](../README.md) has the short version.

Building needs Rust 1.95 or later, a C compiler and, on Linux, the ALSA development files (Fedora: `sudo dnf install gcc pkgconf-pkg-config alsa-lib-devel git`; Debian and Ubuntu: `libasound2-dev` in place of `alsa-lib-devel`, not tried). On macOS, Xcode's command line tools.

```sh
cargo build --release -p anyway-route-cli        # makes target/release/anyway-route

anyway-route devices                             # the output and input devices
anyway-route pair [--interface <...>] [--port <port>] [--name <name>] [--invert] [--link-only]   # the phone's pairing code
sudo anyway-route headless [--undo]              # a box nobody logs in to (docs/service.md)
anyway-route status                              # which version runs, and whether a newer one is ready
anyway-route report [--names] [--out <file>]     # one text file about a fault, names left out; before you stop the engine (docs/patch-file.md)
anyway-route                                     # with no command: `run`, every option at its default
anyway-route run [--interface <interface address or name>] [--device <part of its name>] [--input-device <part of its name>] [--inputs-in-step] [--send-on-wifi] [--send-own-clock] [--ptp auto|never] [--ptp-unicast-leader <address> | --ptp-unicast-serve [--ptp-unicast-client <address>]] [--second-interface <interface address>] [--patch <file>]
```

Where the `anyway` command is installed, `anyway route devices` and `anyway route run ...` run the same program (`anyway` hands any command it does not know to the program `anyway-<command>`).

With no `--interface` (or `--interface auto`) the program chooses the interface at start: of those with an IPv4 address that is not loopback, not in 100.64.0.0/10 and not a container's, a virtual machine's, a VPN's or a bridge's by its name, one with a routable address before one with only a link-local one (169.254.0.0/16: a port with nothing on it, on Windows), then a wired one (on Linux and macOS; Windows does not say which link is wired, so there the default route decides), then the one the default route leaves by; it says which (`interface: eth0 (192.0.2.10), chosen by the program`) and then follows that interface by its name. It keeps looking: when a wired interface gets a routable address while it is on one that is not wired (a cable plugged in after starting on Wi-Fi), or the one in use has had no address, or only a link-local one, for 30 s and another has a better one, it starts the engine again on that one, as for an address change. With none yet, it waits as for a named interface (`--wait-interface`). A new patch is named after the computer (its host name; on a Mac the name in Sharing settings) unless `--name` says otherwise.

`anyway-route run` names the outputs of a new patch from the sound device ("Out 1", "Out 2", ...) and its inputs from the input device ("In 1", "In 2", ...), gives a new patch on a virtual card (`--card virtual`) one send of the card's inputs 1 and 2 named after the computer (an engine with no virtual card gets no send: a sound device's input, such as a microphone, is never sent unasked), holds the input device only while an enabled send takes its inputs (at start its inputs are read without opening it, so its input stays off), says where its patch file is and where AES70 listens (port 65000 unless `--port` says otherwise; `--port` and `--ws-port` must be 49152 to 65535, AES70-3-2024 8.4.3.1.1 and 8.4.3.4.1, or the engine stops at start and says why), and prints each line of its history as it happens, until Ctrl-C. `--device` and `--input-device` are saved to the patch when they differ from it. The inputs of a USB card opened directly on Linux (an ALSA `hw:` device) are sent 12 ms after their capture, all others 25 ms after it; `--inputs-in-step` sends the card's after 25 too, in step with microphones on other computers. It, `--send-on-wifi`, `--send-own-clock`, `--ptp` and `--second-interface` are for this run only, never saved. A send a phone asks for to its own address (see [docs/aes70.md](aes70.md), "A send to a phone") needs none of them: it is always packet-timed on the engine's own clock, so it opens on Wi-Fi and with no PTP lock; `--send-on-wifi` is for the multicast sends. `--ptp never` runs the engine with no PTP at all (`PtpPolicy::Never`): no PTP clock is started, so no PTP socket is opened and nothing is sent to UDP 319 or 320; every stream is timed by its own packets, and the sends by the engine's own clock, as with `--send-own-clock`. It is for a phone and for tests beside a network whose clocks must not be touched; `--ptp auto`, the default, is PTP with packet-timed fallback as always. At Ctrl-C every send is withdrawn, so receivers are told at once that it went. Add `--dns-server <ip:port> --dns-domain <domain>` to find streams without multicast. It serves the routing page and AES70 over WebSocket on port 8080 of the `--interface` address, to the local network only (`--web <port>` for another port, `--no-web` for none, `--page <dir>` to serve a folder of the page's files in place of the page built in; see [docs/aes70.md](aes70.md), "Connecting"). The engine announces itself by DNS-SD (multicast DNS: `_oca._tcp`, and `_ocaws._tcp` unless `--no-web`) under its device name, and says the other AES70 devices it finds; `--no-announce` turns that off, and leaves its sends unlisted the RAVENNA way (below), while it still looks for streams. Streams are found by their SAP announcements and, over multicast DNS, as the sessions RAVENNA devices and other engines list; each send is announced over SAP and listed the RAVENNA way (an `_rtsp._tcp` service of subtype `_ravenna_session` named as the send, its description served over RTSP and HTTP), so a receiver that asks finds it at once rather than at its next SAP announcement (every 30 s). `--discovery sap` keeps the engine off multicast DNS altogether (UDP 5353 is never opened): streams are found over SAP only, sends are not listed, and nothing is announced by DNS-SD; for a small or quiet network, and for tests. The patch file is described in [docs/patch-file.md](patch-file.md). `--profile small` is for a device with little memory: up to 8 streams played and 4 sent, 256 announcements held, 128 devices listed and 6 controllers at once (32, 16, 1,024, 1,024 and 16 without it), and 8 MB of received audio (128): 0.5 MB for a stream and 0.25 MB for each of its channels used here. Of a patch with more, the first that fit run and an alert names the others. With everything at its limit the program keeps within 32 MB (256), as `scripts/test-memory.sh` measures it: see "What it takes" below. With `--metrics <port>` it also serves its metrics in the Prometheus text format at `/metrics` on that port, read-only and to the local network only; the alerts it raises and its event log are read over AES70 and shown on the routing page (see [docs/aes70.md](aes70.md), "Health and alerts" and "Metrics").

**What it takes.** Memory in MB with everything it holds at its limit, by `scripts/test-memory.sh` (on the PC 2026-12-30, for 0.1.0-beta.9; on the Raspberry Pi 2026-12-23, for an earlier version, not measured again since; the PTP clock off, a virtual card with no sound device):

| | `small`, PC (x86-64) | `small`, Raspberry Pi 5 | ordinary, PC | ordinary, Raspberry Pi 5 |
|---|---|---|---|---|
| The program's data | 19.5 | 19.9 | 80.7 | 81.3 |
| of it received audio | 8.0 | 8.0 | 32.0 | 32.0 |
| The program's file, the part in use | 8.3 | 6.5 | 8.3 | 6.5 |
| The system's libraries, the part in use | 3.0 | 2.0 | 3.1 | 2.0 |
| The kernel's, for it | 2.0 | 2.0 | 47.4 | 17.2 |
| Peak of the process, and its budget | 31.7 of 32 | 30.2 of 32 | 199 of 256 | 213 of 256 |

The ordinary peak counts all 128 MB of received audio, of which a virtual card's 64 outputs can use 32. The kernel's share depends on how much waits in the sockets of controllers that do not read (45.8 MB of the 47.4 on the PC, for the ordinary profile).

**Pairing a phone.** The Anyway app on a phone finds an engine without multicast DNS (a phone may lack the multicast entitlement, and many networks keep multicast off their Wi-Fi) by scanning a QR code of this link:

```text
anyway://engine?v=1&name=<name>&a=<ip>:<port>&a=<ip>:<port>...
```

`v=1` is the form; `name` the engine's name, percent-encoded as UTF-8 (all but `A-Z a-z 0-9 - . _ ~`); each `a` an address its AES70 listener (OCP.1 over TCP) is reached at, IPv4 first then IPv6, each family in ascending order, an IPv6 one in brackets, percent-encoded (`a=192.0.2.10:65000&a=%5B2001:db8::7%5D:65000`). Loopback and link-local addresses (169.254/16, fe80::/10) are never listed. Of the others, the code lists the addresses of the local ranges (private, RFC 1918; shared, 100.64.0.0/10; IPv6 unique-local, fc00::/7), which is all the phone takes from a code wherever it is: a link any web page can open must not point a phone at the internet. An engine with no such address (a network numbered with public IPv4 addresses, or with global IPv6 alone) lists its public ones, and the phone takes a public address only when it has an address on the same subnet itself (on Wi-Fi or a wired adapter, never the cellular link). A global IPv6 address beside a private IPv4 one is not listed: the phone reaches the engine without it. The phone holds the devices an engine says it found to the same rule (and takes them only by address, never by a name it would have to look up; at most 64 of them, each dropped a minute after no engine lists it, unless it answers). The listener is on the `--interface` address, so that is the one address today; a listener on every address would list them all. The phone connects by unicast TCP, with no router change. The routing page shows the code under "Pair a phone" (it is served at `/pair.svg`, made at each start of the engine, so after an address change too; the name is the one at that start), the start lines print the link (`pair: anyway://...`), and `anyway-route pair` prints the code in the terminal, then the link: it takes `--interface` and `--port` as `run` does (`--port` 49152 to 65535, or it stops and says why), and the name from `--name`, else the patch file's (`--patch`, `--state-dir`, else the default), else the model name. The code is drawn for a dark terminal; `--invert` for a light one, `--link-only` for the link alone. The code is a QR code at error correction M, made with the `qrcodegen` crate (MIT).

**As a service.** Running it under a supervisor (the interface's name in place of its address, the watchdog, the state and log folders, read-only and pinned, the systemd units and the launchd plist) is in [service.md](service.md) and [dist/](../dist).

Any AES70 controller can patch it. `scripts/bench.py` does it from a terminal with AES70py, a Python AES70 controller library (Python 3.12 or newer; the `promise` package; `AES70PY` may name a source tree):

```sh
scripts/bench.py <interface address> list
scripts/bench.py <interface address> add "Stage box" 1:1 2:2     # stream channel : output
scripts/bench.py <interface address> states
scripts/bench.py <interface address> counters    # lost, late, gaps played, resyncs
scripts/bench.py <interface address> history 20
```

`map`, `enable`, `disable` and `delete` take a subscription's number. Stop the sender and the line `[1] missing` appears within a few seconds; start it and the stream is back. Restart `anyway-route run` and it plays again with no further command.
