#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
#
# Runs the app's tests with an engine on the Mac's loopback for the real core's tests
# (RustCoreLoopbackTests): a throwaway state directory, a null card, no PTP at all
# (--ptp never), no page and no announcement. The engine is stopped when the tests end.
# Builds the core first (scripts/build-core.sh; CORE_CARGO_CONFIG as there). ANYWAY_STREAM, if
# set, names the stream the listen test plays (another machine's send, heard over SAP on the
# phone's interface; the loopback engine's own send is not heard there).
set -eu
cd "$(dirname "$0")/.."
ios="$(pwd)"
root="$(cd ../.. && pwd)"
port="${ENGINE_PORT:-61200}"
./scripts/build-core.sh
set --
[ -n "${CORE_CARGO_CONFIG:-}" ] && set -- --config "$CORE_CARGO_CONFIG"
(cd "$root" && cargo build "$@" -q --release -p anyway-route-cli)
state="$(mktemp -d)"
mkdir -p build
"$root/target/release/anyway-route" run --interface 127.0.0.1 --card null --ptp never --no-web \
  --no-announce --state-dir "$state" --port "$port" --ws-port "$((port + 1))" > build/engine.log 2>&1 &
engine=$!
trap 'kill "$engine" 2>/dev/null; rm -rf "$state"' EXIT
sleep 2
kill -0 "$engine" || { cat build/engine.log; exit 1; }
[ -n "${ANYWAY_STREAM:-}" ] && export TEST_RUNNER_ANYWAY_STREAM="$ANYWAY_STREAM"
TEST_RUNNER_ANYWAY_ENGINE="127.0.0.1:$port" ./scripts/test.sh
