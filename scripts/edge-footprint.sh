#!/usr/bin/env bash
# Measure the edge agent's footprint: binary size, idle memory, and memory and
# throughput while it compiles and prints a batch of template jobs to the
# printer emulator. Linux only (reads /proc).
#
#   bash scripts/edge-footprint.sh [BIN_DIR] [JOBS]
#
# BIN_DIR holds `anoomark` and `anoomark-agent` (default target/release).
# Set RUNNER to run the binaries under an emulator, for example
#   RUNNER=qemu-arm-static bash scripts/edge-footprint.sh dist/armv7 300
# Under qemu-user the memory figures include the emulator itself, so they are
# an upper bound, and timings say nothing about real hardware.
set -euo pipefail

BIN=${1:-target/release}
JOBS=${2:-500}
RUNNER=${RUNNER:-}
WORK=$(mktemp -d)
export ANOOMARK_SECRET=footprint-secret
API=http://127.0.0.1:18081
AUTH="Authorization: Bearer $ANOOMARK_SECRET"

kib() { awk -v k="$1" '/^'"$1"':/ {print $2}' "/proc/$2/status"; }

$RUNNER "$BIN/anoomark" emulate --listen 127.0.0.1:19101 --out "$WORK/printed" 2>"$WORK/printer.log" &
EMU=$!
sed -e 's/127.0.0.1:9100/127.0.0.1:19101/' -e 's/127.0.0.1:8080/127.0.0.1:18081/' \
    -e "s#^spool_dir = \"spool\"#spool_dir = \"$WORK/spool\"#" examples/agent.toml > "$WORK/agent.toml"
$RUNNER "$BIN/anoomark-agent" -c "$WORK/agent.toml" >"$WORK/agent.log" 2>&1 &
AGENT=$!
trap 'kill $EMU $AGENT 2>/dev/null || true; rm -rf "$WORK"' EXIT

for _ in $(seq 1 100); do
  curl -sf $API/healthz >/dev/null && break
  sleep 0.2
done
sleep 1
IDLE_RSS=$(kib VmRSS $AGENT)

DATA=$(tr -d '\n' < examples/templates/product-serial-4x2.data.json)
START=$(date +%s.%N)
for i in $(seq 1 "$JOBS"); do
  printf '{"printer":"DOCK-01","template":"product-serial-4x2","data":%s}\n' \
    "$(echo "$DATA" | sed "s/SN-00012345/SN-$(printf %08d "$i")/")"
done | while read -r body; do
  curl -sf -o /dev/null -H "$AUTH" -H 'Content-Type: application/json' -d "$body" $API/v1/jobs
done
ACCEPTED=$(date +%s.%N)

for _ in $(seq 1 600); do
  [ "$(ls "$WORK/printed"/*.zpl 2>/dev/null | wc -l)" -ge "$JOBS" ] && break
  sleep 0.2
done
DONE=$(date +%s.%N)
PRINTED=$(ls "$WORK/printed"/*.zpl 2>/dev/null | wc -l)
LOAD_RSS=$(kib VmRSS $AGENT)
PEAK_RSS=$(kib VmHWM $AGENT)

size() { stat -c %s "$1" 2>/dev/null || echo "?"; }
echo "machine:        $(uname -m)${RUNNER:+ (binaries run under $RUNNER)}"
echo "anoomark-agent: $(size "$BIN/anoomark-agent") bytes"
echo "anoomark:       $(size "$BIN/anoomark") bytes"
echo "agent RSS idle: ${IDLE_RSS} KiB"
echo "agent RSS after ${JOBS} jobs: ${LOAD_RSS} KiB (peak ${PEAK_RSS} KiB)"
awk -v s="$START" -v a="$ACCEPTED" -v d="$DONE" -v n="$JOBS" 'BEGIN {
  printf "accept:         %.1f jobs/s (sequential curl, includes curl start-up)\n", n/(a-s);
  printf "end to end:     %.1f s for %d labels\n", d-s, n }'
echo "printed:        ${PRINTED}/${JOBS}"
test "$PRINTED" -ge "$JOBS"
