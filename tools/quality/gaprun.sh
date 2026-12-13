#!/bin/bash
# The 60 s gap runs: one host rate per run, count the dropouts the page saw.
#
#   tools/quality/gaprun.sh                     # 48, 44.1 and 96 khz
#   SPC_RATE=44100 tools/quality/gaprun.sh      # one rate
#   STALL=120 tools/quality/gaprun.sh           # block the page 120 ms a second
#
# Needs: a release or debug build of streamtest, playwright in PLAYWRIGHT_DIR
# (default /tmp/measure), and the 60 s source (SPC_SECONDS=60 make_source.py).
# The page's own stutter counter is the result: stutters and gaps per 10 s.
set -u
REPO=$(cd "$(dirname "$0")/../.." && pwd)
cd "$REPO" || exit 1

BIN=${BIN:-./target/debug/streamtest}
PLAYWRIGHT_DIR=${PLAYWRIGHT_DIR:-/tmp/measure}
BASE=${BASE:-http://127.0.0.1:8765}
SOURCE=${SOURCE:-/tmp/source-60s.wav}
DURATION=${DURATION:-62}
STALL=${STALL:-0}
OUT=${OUT:-/tmp/gaps}
RATES=${SPC_RATE:-"48000 44100 96000"}

mkdir -p "$OUT"
cp tools/quality.mjs "$PLAYWRIGHT_DIR/quality.mjs" || exit 1

stop_server() {
  PID=$(ss -ltnp 2>/dev/null | grep 8765 | grep -o "pid=[0-9]*" | cut -d= -f2 | head -1)
  [ -n "${PID:-}" ] && kill "$PID" 2>/dev/null
  sleep 1
}

for rate in $RATES; do
  stop_server
  SPC_WAV="$SOURCE" SPC_RATE="$rate" "$BIN" > "$OUT/server-$rate.log" 2>&1 &
  for _ in $(seq 1 60); do
    ss -ltn | grep -q 8765 && break
    sleep 0.25
  done
  TOKEN=$(grep -o 's=[0-9a-f]*' "$OUT/server-$rate.log" | head -1 | cut -d= -f2)
  echo "=== host rate $rate hz, $DURATION s, stall ${STALL} ms, token ${TOKEN:-none}"
  ( cd "$PLAYWRIGHT_DIR" && SECONDS="$DURATION" STALL="$STALL" OUT="$OUT" BASE="$BASE" \
      PAGE_TOKEN="$TOKEN" NAME="rate-$rate" node quality.mjs > "$OUT/rate-$rate.log" 2>&1 )
  echo "runner exit $?"
  grep -E '"(path|seconds|stutter|overruns|bufferMs|wireKbps|receivedFrames|error)"' "$OUT/rate-$rate.log"
  stop_server
done
echo "done, results in $OUT"
