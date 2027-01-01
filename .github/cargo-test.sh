#!/usr/bin/env bash
# Runs all Rust tests, for ci.yml. Some of them measure time, and the machines
# of CI are shared. So what fails is run once more by itself, and a warning on
# the page of the run tells of it.
set -uo pipefail
log=$(mktemp)
cargo test --workspace --locked --no-fail-fast 2>&1 | tee "$log" && exit
# Cargo ends with what failed, one to a line: "    `-p kadro-gst --lib`". When
# something does not build there is no such list, and nothing to try again.
failed=$(sed -n 's/^    `\(-p .*\)`$/\1/p' "$log")
[ -n "$failed" ] || exit 1
status=0
while read -r target; do
  echo "::warning title=Run again::cargo test $target failed the first time"
  # Several words, each an argument.
  # shellcheck disable=SC2086
  cargo test --locked $target < /dev/null || status=1
done <<< "$failed"
exit $status
