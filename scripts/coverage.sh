#!/usr/bin/env bash
# Runs the tests of `make test` with the code instrumented and fails when they
# cover less than MINIMUM percent of the lines of the code.
#
# cargo-llvm-cov finds only the binaries in `debug/` and `debug/deps/`, and
# cargo 1.100 writes a test binary to `debug/build/<package>/<hash>/out/`, so
# this script asks cargo for the test binaries and runs llvm-cov itself.
#
# `make coverage` runs it, and gives the packages and the features of `make test`
# in CARGO_FLAGS.
set -euo pipefail

MINIMUM=80

root=$(cd "$(dirname "$0")/.." && pwd)
dir=${CARGO_TARGET_DIR:-$root/target}/coverage
tools=$(rustc --print sysroot)/lib/rustlib/$(rustc --print host-tuple)/bin

export CARGO_TARGET_DIR=$dir
export RUSTC_WORKSPACE_WRAPPER=$root/scripts/instrument.sh
export LLVM_PROFILE_FILE=$dir/profiles/%p-%m.profraw
rm -rf "$dir/profiles"

cd "$root"
make test
read -ra flags <<<"$CARGO_FLAGS"
binaries=$(cargo test "${flags[@]}" --no-run --message-format=json | python3 -c '
import json, sys
for line in sys.stdin:
    message = json.loads(line)
    if message.get("profile", {}).get("test") and message.get("executable"):
        print(message["executable"])
')
# The tests of the toy start its binary, which writes profiles too.
binaries+=$'\n'$dir/debug/toy

"$tools/llvm-profdata" merge -sparse "$dir"/profiles/*.profraw -o "$dir/merged.profdata"
objects=()
while read -r binary; do
    objects+=(-object "$binary")
done <<<"$binaries"
options=(-instr-profile="$dir/merged.profdata" "${objects[@]}"
    -ignore-filename-regex="/rustc/|/\.cargo/(registry|git)/|/tests/|/examples/|^$dir/")
"$tools/llvm-cov" report "${options[@]}"
"$tools/llvm-cov" export -summary-only "${options[@]}" | python3 -c '
import json, sys
lines = json.load(sys.stdin)["data"][0]["totals"]["lines"]["percent"]
minimum = float(sys.argv[1])
if lines < minimum:
    sys.exit(f"coverage: {lines:.2f}% of the lines, under the minimum of {minimum:g}%")
print(f"coverage: {lines:.2f}% of the lines, the minimum is {minimum:g}%")
' "$MINIMUM"
