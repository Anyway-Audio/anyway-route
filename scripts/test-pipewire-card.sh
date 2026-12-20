#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
#
# Tests the Linux virtual sound card (feature `pipewire`) on a PipeWire and WirePlumber of
# its own: crates/anyway-route/tests/pipewire_default.rs, which checks the card's names and
# that WirePlumber never makes it the default output or input on its own.
#
# The private PipeWire has a runtime, state and config directory of its own (a new temporary
# one), loads no conf.d snippets (no AirPlay discovery), and its WirePlumber watches no sound
# devices, Bluetooth or cameras and has no D-Bus: nothing of the session of the person running
# it is changed, its sound devices and remembered defaults included (the system's PipeWire and
# WirePlumber configuration is only read). Both are stopped at the end.
#
# Needs pipewire, wireplumber (0.5) and the PipeWire tools (pw-cli, pw-metadata). Arguments
# go to cargo test, e.g. `scripts/test-pipewire-card.sh --locked`.
#
#   scripts/test-pipewire-card.sh [cargo test arguments]

set -euo pipefail

for tool in pipewire wireplumber pw-cli pw-metadata; do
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

mkdir -p "$dir/run" "$dir/state" "$dir/config/wireplumber/wireplumber.conf.d"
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
if ! cargo test -p anyway-route --features pipewire --test pipewire_default "$@" -- --ignored; then
  echo "--- wireplumber.log" >&2
  tail -n 40 "$dir/wireplumber.log" >&2
  exit 1
fi
