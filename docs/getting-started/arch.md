# Anyway Route on Arch Linux

From Anyway Audio's own pacman repository, signed: one `pacman` line installs the engine, the
Anyway Route sound card and the routing page, starts Anyway Route as your service and keeps it
running from boot, and `pacman -Syu` brings each new version. x86-64 and arm64 (arm64 not yet
tried on a real machine).

The repository has served packages since 0.1.0-beta.3 (`anyway-route` and
`anyway-route-desktop`, for x86_64 and aarch64, with a signed database).

## Add the repository

The repository's key, checked before pacman trusts it:

```
key=$(mktemp)
curl -fsSL -o "$key" https://anyway-audio.github.io/pacman/anyway-pacman-key.asc
gpg --show-keys "$key"
```

`gpg` prints the fingerprint without spaces; it must be exactly:

    0A39 5FE1 B1EB F736 9B29  B554 270D 388D F632 7D59

(an Ed25519 signing key named "Anyway Audio pacman repository", with no expiry). Only then:

```
sudo pacman-key --add "$key"
sudo pacman-key --lsign-key 0A395FE1B1EBF7369B29B554270D388DF6327D59
```

`--lsign-key` makes pacman trust packages signed with that key from **any** repository, not
only this one (pacman has no per-repository keys). The key signs only Anyway Audio's
repository.

And the repository, at the end of `/etc/pacman.conf`:

```
printf '\n[anyway]\nSigLevel = Required DatabaseRequired\nServer = https://anyway-audio.github.io/pacman/$arch\n' | sudo tee -a /etc/pacman.conf
```

That adds these lines (pacman fills in `$arch` itself):

```
[anyway]
SigLevel = Required DatabaseRequired
Server = https://anyway-audio.github.io/pacman/$arch
```

## Install

On a desktop (PipeWire, the sound server of current Arch desktops):

```
sudo pacman -Syu anyway-route-desktop
```

It says which sound card it chose (`Sound card: --card virtual ...`, the Anyway Route sound
card among your outputs and inputs, where PipeWire is your sound server; else `--card null`),
keeps a `--card` you had already chosen, and starts Anyway Route as a service of your user from
boot. Its routing page's address:

```
journalctl --user -u anyway-route -o cat | grep 'web:'
```

(if that shows nothing yet, wait a few seconds; or open `http://<this computer's name>.local:8080/`.)
Then: [Your first route](first-route.md).

On a server, or a computer with no PipeWire: `sudo pacman -Syu anyway-route`, the same program
without the sound card. Installing one asks to remove the other (answer `y`).

Use one way, not two. **Already installed with the install line?** Remove that first (your
routing and your choice of card are kept):

```
curl -fsSL https://raw.githubusercontent.com/Anyway-Audio/anyway-route/main/scripts/install.sh | sh -s -- --uninstall
```

**Installed `anyway-route-bin` from the AUR?** pacman asks to replace it (answer `y`).

## Firewall

The package does not change it. The ports: PTP 319-320/udp, audio 5004/udp, announcements
9875/udp, multicast DNS 5353/udp, IGMP, the routing page 8080/tcp, AES70 65000-65001/tcp
(`/usr/share/doc/anyway-route-desktop/README.Arch` has the ufw and firewalld lines).

## Update, remove

`sudo pacman -Syu` updates it with the rest of the system. It stops nothing: a running
engine goes on, and the update says what to type to change over (its sound stops for a few seconds
then); `anyway-route status` says it again. `sudo pacman -R anyway-route-desktop` stops and removes it; your routing
(`~/.config/anyway-route`) is kept.
