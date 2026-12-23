#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
#
# Tests fuzz/run.sh --quiet with a stand-in for cargo: a target that crashes is named and
# nothing of its input or of the fuzzer's output is shown or kept; a clean run says so. Runs on
# a copy, and needs no fuzzing toolchain.
set -euo pipefail
work="$(mktemp -d)"
trap 'rm -rf -- "$work"' EXIT
mkdir -p "$work/fuzz/corpus/zz" "$work/bin"
cp "$(dirname "$0")/run.sh" "$work/fuzz/"
cat >"$work/bin/cargo" <<'STUB'
#!/usr/bin/env bash
if [ "$3" = list ]; then echo zz; exit; fi
if [ "${STUB_CRASH:-}" = 1 ]; then
    mkdir -p artifacts/zz
    echo SECRETINPUT >artifacts/zz/crash-0123
    echo "panicked: left: SECRETINPUT"
    exit 77
fi
echo "$*" >"$RUNNER_TEMP/args"
echo "Done 1000 runs in 1 second(s)"
STUB
chmod +x "$work/bin/cargo"
export PATH="$work/bin:$PATH" RUNNER_TEMP="$work"
fail() { echo "test-run: FAIL: $1" >&2; exit 1; }
out="$("$work/fuzz/run.sh" 1 --quiet 2>&1)" || fail "a clean run failed"
grep -q "Done 1000 runs" <<<"$out" || fail "a clean run does not say its totals"
FUZZ_SEED=77 "$work/fuzz/run.sh" --quiet >"$work/out" 2>&1 || fail "--quiet alone failed"
grep -q -- "-max_total_time=30 -seed=77" "$work/args" || fail "--quiet alone is not 30 s, or the seed is not given"
grep -q "seed 77" "$work/out" || fail "the seed is not said"
"$work/fuzz/run.sh" 1 --loud >/dev/null 2>&1 && fail "an unknown option was taken"
status=0
out="$(STUB_CRASH=1 "$work/fuzz/run.sh" 1 --quiet 2>&1)" || status=$?
[ "$status" -eq 1 ] || fail "a crash exited $status"
grep -Eq "FUZZ_SEED=[1-9][0-9]* " <<<"$out" || fail "a crash does not say its seed"
grep -q "fuzz target zz failed" <<<"$out" || fail "a crash does not name its target"
! grep -q -e SECRET -e panicked <<<"$out" || fail "a crash shows its input"
[ ! -e "$work/fuzz/artifacts/zz" ] || fail "the crashing input was left"
echo "test-run: all passed"
