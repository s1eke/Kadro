#!/usr/bin/env bash
# Tests the app on its real core, without a screen: tools/test.sh [FILE…]
# Two servers with the sample films run meanwhile, for the tests in tests/cloud.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --quiet --manifest-path ../Cargo.toml -p kadro-origin
origin="${CARGO_TARGET_DIR:-../target}/debug/kadro-origin"
"$origin" --listen 127.0.0.1:18391 tests/films & free=$!
"$origin" --listen 127.0.0.1:18392 --login digest tests/films & locked=$!
trap 'kill $free $locked 2>/dev/null' EXIT
[ $# -gt 0 ] || set -- tests/*.test.ts* tests/cloud/*.test.ts*
nsh test "$@"
