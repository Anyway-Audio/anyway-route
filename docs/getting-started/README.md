# Getting started with Anyway Route

Anyway Route lets you patch network audio from a web page: in a grid of every channel sent and every output that can play it, you click where the two meet, and that computer plays it. It works with AES67 devices, including Dante devices with AES67 turned on.

## What you need

- A computer to run it on, connected to your audio network **by an Ethernet cable** (Wi-Fi works for trying it, not for sending audio).
- Something to hear: the computer's own speakers or headphone output, or a USB audio interface plugged into it.
- Something to listen to: a Dante or AES67 device on the same network, or a second computer running Anyway Route.
- A phone, tablet or computer with a web browser on the same network, to open the routing page.

## Pick your computer

| Computer | How well it works today | Guide |
|---|---|---|
| Raspberry Pi 4 or 5 (Raspberry Pi OS, 64-bit) | Runs as a service and serves the routing page. Playing audio on a Pi has not been tried yet. | [raspberry-pi.md](raspberry-pi.md) |
| Linux desktop or laptop (Ubuntu 22.04 or later, Debian 12 or later, Fedora) | Runs, serves the page and finds the other engines. Playing a Dante device's stream on Linux has not been tried yet. | [linux.md](linux.md) |
| Linux desktop or laptop with Arch Linux | As the line above, from Anyway Audio's own pacman repository (not open yet). | [arch.md](arch.md) |
| Mac with Apple silicon (M1 or later) | Has received a Dante device's AES67 stream. The program is signed with a Developer ID and the package notarized by Apple; macOS may ask for permission to use the local network. | [macos.md](macos.md) |
| Windows 10 or 11 (x86-64) | **Not supported yet.** It has only been run in tests on one computer, never on a real network. Try it only if you want to help find what breaks. | [windows.md](windows.md) |
| Intel Mac, 32-bit Raspberry Pi OS, Raspberry Pi 3 or older | No ready-made program. | |

Then: [Your first route](first-route.md): open the page, see your devices, make a route and hear it.

## From crates.io (developers)

If you have Rust 1.95 or later, you can build the program from crates.io instead of using a ready-made one:

    cargo install anyway-route-cli --version 0.1.0-beta.2 --locked

The crate is `anyway-route-cli`; the program it installs is `anyway-route`, in `~/.cargo/bin`. On Linux this needs a C compiler and the ALSA development files first (Fedora: `sudo dnf install gcc pkgconf-pkg-config alsa-lib-devel`; Debian, Ubuntu and Raspberry Pi OS: `sudo apt install build-essential pkg-config libasound2-dev`); on macOS, Xcode's command line tools. On Linux, `--features pipewire` adds the virtual sound card (`--card virtual`); it also needs libpipewire-0.3's headers and libclang (Fedora: `pipewire-devel clang-devel`; Debian and Ubuntu: `libpipewire-0.3-dev libclang-dev`). Without it `--card virtual` runs the null card. It installs the program only, not the service files the install scripts above put in place: see [running.md](../running.md) to run it.

## Things to know first

- **There is no login.** Anyone on your network can open the routing page and change the routing. Use it only on a network you trust.
- It is early software (beta). Tell us what went wrong, or right, in [GitHub issues](https://github.com/Anyway-Audio/anyway-route/issues).
- To update it later, run the same install command again. To remove it, see the end of your computer's guide.
