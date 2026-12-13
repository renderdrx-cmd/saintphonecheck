#!/bin/bash
# The feature runs: meter, mono, two phones, reconnect, and the buffer floors.
#
#   tools/quality/features.sh            # all phases
#   PHASE=meter tools/quality/features.sh
#   PHASE=rates PHASE_RATE=44100 tools/quality/features.sh
#   PHASE=hard FLOOR=60 tools/quality/features.sh   # 200 ms block, floor 60 ms
#
# FLOOR asks the page for a lower buffer floor than its default; leave it out
# to test the default the plug-in ships with.
#
# Needs streamtest, playwright in PLAYWRIGHT_DIR, and the sources:
#   SPC_SECONDS=60 python3 tools/quality/make_source.py
#   SPC_SIGNAL=sine-left python3 tools/quality/make_source.py
#   SPC_SIGNAL=sine python3 tools/quality/make_source.py
set -u
REPO=$(cd "$(dirname "$0")/../.." && pwd)
cd "$REPO" || exit 1

BIN=${BIN:-./target/debug/streamtest}
PLAYWRIGHT_DIR=${PLAYWRIGHT_DIR:-/tmp/measure}
BASE=${BASE:-http://127.0.0.1:8765}
SOURCE=${SOURCE:-/tmp/source-60s.wav}
SINE=${SINE:-/tmp/sine-left-10s.wav}
OUT=${OUT:-/tmp/features}
PHASE=${PHASE:-all}
RATES=${PHASE_RATE:-"48000 44100 96000"}
FLOOR=${FLOOR:-}

mkdir -p "$OUT"
cp tools/quality/features.mjs "$PLAYWRIGHT_DIR/features.mjs" || exit 1

stop_server() {
  PID=$(ss -ltnp 2>/dev/null | grep 8765 | grep -o "pid=[0-9]*" | cut -d= -f2 | head -1)
  [ -n "${PID:-}" ] && kill "$PID" 2>/dev/null
  sleep 1
}

# run <name> <wav> <rate> <env assignments...>
run() {
  local name=$1 wav=$2 rate=$3
  shift 3
  stop_server
  SPC_WAV="$wav" SPC_RATE="$rate" "$BIN" > "$OUT/server-$name.log" 2>&1 &
  for _ in $(seq 1 60); do
    ss -ltn | grep -q 8765 && break
    sleep 0.25
  done
  echo "=== $name (host rate $rate)"
  ( cd "$PLAYWRIGHT_DIR" && env OUT="$OUT" BASE="$BASE" NAME="$name" "$@" node features.mjs > "$OUT/$name.log" 2>&1 )
  echo "runner exit $?"
  python3 - "$OUT/$name.json" <<'PY'
import json, sys
d = json.load(open(sys.argv[1]))
print(f"  seconds {d['seconds']}  stall {d['stallMs']}  monoAt {d['monoAt']}  offline {d['offlineAt']}")
for p in d['phones']:
    print(f"  phone {p['index']}: state {p['state']}  gaps {p['gaps']} (stutters {p['stutters']}, overruns {p['overruns']})"
          f"  buffer {p['bufferMs']} ms  mono {p['mono']}  reconnects {p['reconnects']}  help {p['help']}")
    d = p.get('delay') or {}
    print(f"    floor {p.get('floorMs')} ms  queued {d.get('queuedMs')} ms  buffer {d.get('bufferMs')} ms"
          f"  device {d.get('deviceMs')} ms (base {d.get('baseMs')}, out {d.get('outputMs')})"
          f"  wire {d.get('wireMs')} ms  rtt {d.get('rttMs')} ms  total {d.get('totalMs')} ms")
    print(f"    line: {p.get('text')}  ctx {p.get('ctxRate')} hz  grows {p.get('grows')}")
    print(f"    target settled {p.get('bufferSettled')} ms  max {p.get('bufferMax')} ms"
          f"  queue settled {p.get('queueSettled')} ms  median {p.get('queueMed')} ms")
    for e in (p.get('events') or [])[:12]:
      print(f"      {e['atMs']} ms: {e['why']} -> target {e['targetMs']} ms, queue {e['queueMs']} ms")
    if len(p.get('events') or []) > 12:
      print(f"      ... {len(p.get('events')) - 12} more")
    print(f"    meter peak {p['meter']['peakLdb']} / {p['meter']['peakRdb']} db  short-term {p['meter']['lufs']} lufs  ({p['meterSamples']} samples)")
    print(f"    states seen: {', '.join(p['states'])}")
PY
  stop_server
}

if [ "$PHASE" = "all" ] || [ "$PHASE" = "rates" ]; then
  for rate in $RATES; do
    run "feat-$rate" "$SOURCE" "$rate" PAGES=2 STALL=120 SECONDS=25 MONO_AT=8
  done
fi

# the harder case: 200 ms of blocked main thread every second, which is what a
# phone on a busy wifi does when it knows nothing about the page
if [ "$PHASE" = "all" ] || [ "$PHASE" = "hard" ]; then
  for rate in $RATES; do
    run "hard-$rate${FLOOR:+-floor$FLOOR}" "$SOURCE" "$rate" PAGES=2 STALL=200 SECONDS=25 MONO_AT=8
  done
fi

if [ "$PHASE" = "all" ] || [ "$PHASE" = "reconnect" ]; then
  run reconnect "$SOURCE" 48000 PAGES=1 SECONDS=24 OFFLINE_AT=7 OFFLINE_FOR=4
fi

if [ "$PHASE" = "all" ] || [ "$PHASE" = "meter" ]; then
  # the BS.1770 reference: one channel at -20 dbfs reads -23.0 lufs
  run meter "$SINE" 48000 PAGES=1 SECONDS=12
fi

if [ "$PHASE" = "all" ] || [ "$PHASE" = "meter-stereo" ]; then
  # the same sine on both channels: 3 lu more, because the channels add up
  run meter-stereo "${SINE_STEREO:-/tmp/sine-10s.wav}" 48000 PAGES=1 SECONDS=12
fi

echo "done, results in $OUT"
