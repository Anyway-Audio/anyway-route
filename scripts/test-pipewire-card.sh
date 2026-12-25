#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
#
# Tests the Linux virtual sound card (feature `pipewire`) on a PipeWire and WirePlumber of
# its own: crates/anyway-route/tests/pipewire_default.rs, which checks the card's names, that
# WirePlumber never makes it the default output or input on its own, that the card is at
# unity gain even where WirePlumber remembers a lower volume for it (this WirePlumber is made
# to remember 40 % for it, as a laptop's did), and that each stream the
# engine plays to one of the machine's outputs goes to that one and nowhere else, whatever comes,
# goes, is made the default or is moved, and is heard there on its own channels.
#
# The private PipeWire has a runtime, state and config directory of its own (a new temporary
# one), loads no conf.d snippets (no AirPlay discovery), and its WirePlumber watches no sound
# devices, Bluetooth or cameras and has no D-Bus: nothing of the session of the person running
# it is changed, its sound devices and remembered defaults included (the system's PipeWire and
# WirePlumber configuration is only read). Both are stopped at the end.
#
# Needs pipewire, wireplumber (0.5, or 0.4 as Debian 12 has) and the PipeWire tools (pw-cli,
# pw-metadata, pw-link, pw-cat). Arguments go to cargo test, e.g.
# `scripts/test-pipewire-card.sh --locked`.
#
#   scripts/test-pipewire-card.sh [cargo test arguments]
#   scripts/test-pipewire-card.sh --run COMMAND [ARGUMENTS]
#       that command on the private PipeWire in place of the tests, as the page's scene of the
#       sound outputs: ... --run env E2E_SCENE=outputs ANYWAY_ROUTE=... node page/tests/e2e.mjs

set -euo pipefail

for tool in pipewire wireplumber pw-cli pw-metadata pw-link pw-cat; do
  command -v "$tool" >/dev/null || { echo "$tool is not installed" >&2; exit 1; }
done
system_conf=
for dir in /usr/share/pipewire /etc/pipewire; do
  [ -f "$dir/pipewire.conf" ] && system_conf="$dir/pipewire.conf"
done
[ -n "$system_conf" ] || { echo "pipewire.conf is not found" >&2; exit 1; }

dir=$(mktemp -d "${TMPDIR:-/tmp}/anyway-pw.XXXXXX")
# A socket's path has at most 107 bytes.
if [ ${#dir} -gt 80 ]; then rmdir "$dir"; dir=$(mktemp -d /tmp/anyway-pw.XXXXXX); fi
pids=()
finish() {
  for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null || true; done
  for pid in "${pids[@]}"; do wait "$pid" 2>/dev/null || true; done
  rm -rf "$dir"
}
trap finish EXIT

mkdir -p "$dir/run" "$dir/state" "$dir/config/wireplumber/wireplumber.conf.d" \
  "$dir/config/wireplumber/main.lua.d" "$dir/config/wireplumber/bluetooth.lua.d"
chmod 700 "$dir/run"
# Under a name of its own, so that no pipewire.conf.d snippet is read.
cp "$system_conf" "$dir/private.conf"
cat >"$dir/config/wireplumber/wireplumber.conf.d/90-private.conf" <<'EOF'
wireplumber.profiles = {
  main = {
    monitor.alsa = disabled
    monitor.alsa-midi = disabled
    monitor.bluez = disabled
    monitor.bluez-midi = disabled
    monitor.libcamera = disabled
    monitor.v4l2 = disabled
    support.reserve-device = disabled
    support.portal-permissionstore = disabled
    support.logind = disabled
    support.dbus = disabled
  }
}
EOF
# The same for WirePlumber 0.4 (Debian 12), which reads Lua instead: after its 50-*-config
# files and before its 90-enable-all.lua, which starts what is still enabled. Without it
# that WirePlumber exits here (the flatpak portal and logind want D-Bus).
cat >"$dir/config/wireplumber/main.lua.d/80-private.lua" <<'EOF'
alsa_monitor.enabled = false
v4l2_monitor.enabled = false
libcamera_monitor.enabled = false
default_access.properties["enable-flatpak-portal"] = false
EOF
cat >"$dir/config/wireplumber/bluetooth.lua.d/80-private.lua" <<'EOF'
bluez_monitor.enabled = false
EOF

# Volumes WirePlumber remembers for the card's nodes: 40 %
# (0.064 linear, -23.88 dB), which the card must not take.
mkdir -p "$dir/state/wireplumber"
low4='{"mute":false, "volume":1.000000, "channelVolumes":[0.064000, 0.064000, 0.064000, 0.064000], "channelMap":["AUX0", "AUX1", "AUX2", "AUX3"]}'
low2='{"mute":false, "volume":1.000000, "channelVolumes":[0.064000, 0.064000], "channelMap":["FL", "FR"]}'
cat >"$dir/state/wireplumber/stream-properties" <<EOF
[stream-properties]
Audio/Sink:media.name:anyway-route=$low4
Audio/Source:media.name:anyway-route=$low2
EOF
# The same in WirePlumber 0.4's own store, one line for each value.
old04() { # key, channel volumes, channel map
  printf '%s:volume=1.000000\n%s:mute=false\n%s:channelVolumes=%s\n%s:channelMap=%s\n' \
    "$1" "$1" "$1" "$2" "$1" "$3"
}
{
  echo '[restore-stream]'
  old04 'Audio/Sink:media.name:anyway-route' '0.064000;0.064000;0.064000;0.064000;' 'AUX0;AUX1;AUX2;AUX3;'
  old04 'Audio/Source:media.name:anyway-route' '0.064000;0.064000;' 'FL;FR;'
} >"$dir/state/wireplumber/restore-stream"

export XDG_RUNTIME_DIR="$dir/run" PIPEWIRE_RUNTIME_DIR="$dir/run"
export XDG_STATE_HOME="$dir/state" XDG_CONFIG_HOME="$dir/config"
export DBUS_SESSION_BUS_ADDRESS="unix:path=$dir/no-bus"
unset PIPEWIRE_REMOTE PIPEWIRE_CONFIG_NAME

PIPEWIRE_CONFIG_NAME="$dir/private.conf" pipewire >"$dir/pipewire.log" 2>&1 &
pids+=($!)
for _ in $(seq 50); do [ -S "$dir/run/pipewire-0" ] && break; sleep 0.1; done
[ -S "$dir/run/pipewire-0" ] || { cat "$dir/pipewire.log" >&2; echo "PipeWire did not start" >&2; exit 1; }
wireplumber >"$dir/wireplumber.log" 2>&1 &
pids+=($!)
for _ in $(seq 50); do
  found=$(timeout 1 pw-metadata -n default 0 2>/dev/null || true)
  grep -q 'Found "default"' <<<"$found" && break
  sleep 0.1
done
grep -q 'Found "default"' <<<"$found" && kill -0 "${pids[1]}" 2>/dev/null || {
  cat "$dir/wireplumber.log" >&2; echo "WirePlumber did not start" >&2; exit 1
}

export ANYWAY_ROUTE_PRIVATE_PIPEWIRE="$dir/run"
if [ "${1:-}" = --run ]; then
  shift
  "$@"
  exit
fi
if ! cargo test -p anyway-route --features pipewire --test pipewire_default "$@" -- --ignored --test-threads=1; then
  echo "--- wireplumber.log" >&2
  tail -n 40 "$dir/wireplumber.log" >&2
  exit 1
fi
