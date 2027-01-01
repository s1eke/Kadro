#!/usr/bin/env bash
# Runs the Rust tests of some crates, for ci.yml: cargo-test.sh --workspace
# Some of them measure time, and the machines of CI are shared. So what fails is
# run once more, one test after the other, and a warning on the page of the run
# tells of it.
set -uo pipefail
log=$(mktemp)
all=(cargo test --locked --no-fail-fast "$@")
"${all[@]}" 2>&1 | tee "$log" && exit
# A line for each test that failed: "remux::tests::takes_blocks_apart". One that
# crashes takes the others with it, and nobody says which it was. Then it is what
# Cargo calls all of them: "-p kadro-gst --lib". When something does not build
# there is nothing to try again.
failed=$(awk '
  /^failures:$/ { list = 1; names = "" } # It comes twice. The names are behind the last.
  list && /^    [^ ]+$/ { names = names $1 "\n" }
  /^test result:/ { told = list ? names : ""; list = 0 }
  /test failed, to rerun pass `/ { split($0, part, "`"); printf "%s", (told ? told : part[2] "\n"); told = "" }
' "$log")
[ -n "$failed" ] || exit 1
status=0
tests=()
while read -r one; do
  echo "::warning title=Run again::$one failed the first time"
  if [[ $one == -p* ]]; then
    # Several words, each an argument.
    # shellcheck disable=SC2086
    cargo test --locked $one -- --test-threads 1 < /dev/null || status=1
  else
    tests+=("$one")
  fi
done <<< "$failed"
if [ ${#tests[@]} -gt 0 ]; then
  # With the same crates as before, or Cargo would build most of them anew.
  "${all[@]}" -- --exact "${tests[@]}" --test-threads 1 2>&1 | tee "$log" || status=1
  # Where no test has such a name, none fails either.
  passed=$(awk '/^test result: ok/ { all += $4 } END { print all + 0 }' "$log")
  [ "$passed" -ge ${#tests[@]} ] || status=1
fi
exit $status
