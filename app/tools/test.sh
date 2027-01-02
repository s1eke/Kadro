#!/usr/bin/env bash
# Tests the app on its real core, without a screen: tools/test.sh [FILE…]
# With --desktop, films play in it too: the system's windows and its player are
# real then, though nobody sees them.
# Two servers with the sample films run meanwhile, one of them shares them over
# NFS as well. Others have films with nothing in them: one of these is slow, and
# sends them from their beginning only, and one has many folders and takes its
# time for each.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --quiet --manifest-path ../Cargo.toml -p kadro-origin
origin="${CARGO_TARGET_DIR:-../target}/debug/kadro-origin"
"$origin" --listen 127.0.0.1:18391 --nfs 127.0.0.1:18394 tests/films & free=$!
"$origin" --listen 127.0.0.1:18392 --login digest tests/films & locked=$!
empty=$(mktemp -d)
truncate -s 4G "$empty/Long.mp4"
truncate -s 60M "$empty/First.mp4" "$empty/Second.mp4" "$empty/Third.mp4"
# Each of these is taken away by one test, at any time while the others run: none of those is to need it.
truncate -s 60M "$empty/Short.mp4" "$empty/Lost.mp4"
"$origin" --listen 127.0.0.1:18393 "$empty" & long=$!
"$origin" --listen 127.0.0.1:18395 --no-ranges --total 1M "$empty" & slow=$!
reels=$(mktemp -d)
for number in $(seq 101 140); do
  mkdir "$reels/Reel ${number#1}, 50%"
  truncate -s 60M "$reels/Reel ${number#1}, 50%/Film ${number#1}.mp4"
done
"$origin" --listen 127.0.0.1:18396 --delay 150 "$reels" & many=$!
stop() {
  kill $free $locked $long $slow $many 2>/dev/null || true
  rm -r "$empty" "$reels" ${home:+"$home"}
}
trap stop EXIT
if [ "$(uname -s)" = Linux ]; then
  # The folders it looks into are new ones, and so is the library that films play with. There is a film in them, as on
  # most computers. Elsewhere it looks into the user's, and on the machines of CI nothing is in those.
  home=$(mktemp -d)
  mkdir -p "$home/Videos/Series"
  cp "tests/films/Harbour (2019).mp4" "$home/Videos/Island.mp4"
  printf 'XDG_VIDEOS_DIR="%s/Videos"\nXDG_DOWNLOAD_DIR="%s"\nXDG_PICTURES_DIR="%s"\n' \
    "$home" "$home" "$home" > "$home/user-dirs.dirs"
  export XDG_CONFIG_HOME=$home
fi
# Some measure time, and the machines of CI are shared: what fails there is run once more, and NSH tells of it.
again=${CI:+--retry 1}
if [ "${1:-}" != --desktop ]; then
  [ $# -gt 0 ] || set -- tests/*.test.ts* tests/cloud/*.test.ts*
  # Nothing is kept: the system has one place for passwords, and those of the user's own Kadro are in it.
  KADRO_FORGETFUL=1 LANG=en_US.UTF-8 nsh test $again "$@"
  exit
fi
shift
[ $# -gt 0 ] || set -- tests/desktop/*.test.ts*
if [ "$(uname -s)" != Linux ]; then
  nsh test $again "$@" --headless --target "$(case $(uname -s) in Darwin) echo macos ;; *) echo windows ;; esac)"
  exit
fi
# Two films are in formats that nothing decodes while the tests run.
without=$(printf '%s:NONE,' theoradec avdec_theora vorbisdec avdec_vorbis ivorbisdec)
GST_PLUGIN_FEATURE_RANK=${without%,} LANG=en_US.UTF-8 nsh test $again "$@" --target linux --headless
