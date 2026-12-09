#!/bin/bash
# Run one block of a selfplay test on this machine (e.g. a cloud session) and
# print its STATS line for scripts/pool.py.
#   scripts/run_chunk.sh OUT.txt SECONDS selfplay-options...
# Downloads the ENABLE word list if missing, builds, runs selfplay under a time
# limit (being cut off by the limit is normal), then summarises. WORDS, LEAVES
# and WINPROB override the word list, leave file and win-probability file.
set -u
out=$1; secs=$2; shift 2
cd "$(dirname "$0")/.."
words=${WORDS:-words/enable.txt}
if [ ! -s "$words" ]; then
  mkdir -p "$(dirname "$words")"
  curl -sSfL -o "$words" https://raw.githubusercontent.com/dolph/dictionary/master/enable1.txt || { echo "could not download the word list"; exit 1; }
fi
leaves=${LEAVES:-leaves/enable.txt}
winprob=${WINPROB:-winprob/enable.txt}
cargo build --release -q || exit 1
timeout "$secs" target/release/scrabble-bot "$words" selfplay --leaves "$leaves" --winprob "$winprob" "$@" > "$out"
scripts/stats.sh "$out"
