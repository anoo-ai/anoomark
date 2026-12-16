#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only
# Copyright (c) 2026 ANOO Intelligence, LLC
#
# Edge benchmark: how small, how fast to start and how much work per CPU
# second the AnooMark edge agent is on the machine it runs on. Linux only
# (reads /proc). Needs bash, curl and coreutils; nothing else.
#
#   bash scripts/edge-bench.sh [BIN_DIR] [JOBS] [COLD_RUNS]
#
# BIN_DIR holds `anoomark` and `anoomark-agent` (default target/release); use
# the unpacked release archive to measure exactly what users download.
# JOBS (default 1000) template labels are sent for the throughput runs, and
# the agent is cold-started COLD_RUNS (default 20) times.
#
# What it measures, in this order:
#   1. size on disk of both binaries
#   2. cold start: process start until /healthz answers, and until the first
#      label sent right after start is printed (fresh spool every run)
#   3. memory: resident set idle, after the load, and peak (VmHWM)
#   4. throughput: JOBS jobs, one curl process reusing a keep-alive
#      connection, first sequentially (one at a time, as an ERP posts) and then
#      8 in flight; accept rate, labels printed per second end to end, and the
#      agent's own CPU time per 1,000 labels (from /proc/<pid>/stat)
#
# Every label is compiled from a template, spooled to disk before the API
# answers, and sent over TCP to the AnooMark printer emulator, which writes it
# to a file. The emulator runs on the same machine and shares its CPU.
#
# Set RUNNER to run the binaries under an emulator (RUNNER=qemu-arm). Under
# qemu-user, memory includes the emulator and times say nothing about real
# hardware. Set OUT=file.json to also write the results as JSON.
# To model a small board, run the whole script in a cgroup, for example
#   sudo systemd-run --scope -p CPUQuota=100% -p MemoryMax=256M \
#     --uid="$(id -u)" bash scripts/edge-bench.sh dist 1000
set -euo pipefail

BIN=${1:-target/release}
JOBS=${2:-1000}
COLD=${3:-20}
RUNNER=${RUNNER:-}
OUT=${OUT:-}
ROOT=$(cd "$(dirname "$0")/.." && pwd)
WORK=$(mktemp -d)
export ANOOMARK_SECRET=bench-secret
PORT=18082
PRN=19102
API=http://127.0.0.1:$PORT
AUTH="Authorization: Bearer $ANOOMARK_SECRET"
CLK=$(getconf CLK_TCK)

PIDS=()
cleanup() { kill "${PIDS[@]}" 2>/dev/null || true; wait 2>/dev/null || true; rm -rf "$WORK"; }
trap cleanup EXIT

now_us() { local t=${EPOCHREALTIME/./}; echo "$t"; }
kib() { awk -v k="$1:" '$1 == k {print $2}' "/proc/$2/status"; }
cpu_ticks() { awk '{print $14 + $15}' "/proc/$1/stat"; }
printed() { find "$WORK/printed" -name '*.zpl' 2>/dev/null | wc -l; }

# /healthz over bash's /dev/tcp: no process start per poll, so the cold start
# figure is not inflated by the probe itself.
healthy() {
  { exec 3<>"/dev/tcp/127.0.0.1/$PORT"; } 2>/dev/null || return 1
  printf 'GET /healthz HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n' >&3
  local line=""
  IFS= read -r -t 2 line <&3 || true
  exec 3<&- 3>&-
  [[ $line == *" 200 "* ]]
}

wait_printed() { # wait until at least $1 labels are in the emulator's output
  for _ in $(seq 1 6000); do
    [ "$(printed)" -ge "$1" ] && return 0
    sleep 0.01
  done
  echo "timed out waiting for $1 labels (have $(printed))" >&2
  return 1
}

sed -e "s/127.0.0.1:9100/127.0.0.1:$PRN/" -e "s/127.0.0.1:8080/127.0.0.1:$PORT/" \
    -e "s#^spool_dir = \"spool\"#spool_dir = \"$WORK/spool\"#" \
    -e "s#^templates_dir = \"examples/templates\"#templates_dir = \"$ROOT/examples/templates\"#" \
    "$ROOT/examples/agent.toml" > "$WORK/agent.toml"

DATA=$(tr -d '\n' < "$ROOT/examples/templates/product-serial-4x2.data.json")
job() { # job body for serial number $1
  printf '{"printer":"DOCK-01","template":"product-serial-4x2","data":%s}' \
    "${DATA/SN-00012345/SN-$(printf %08d "$1")}"
}

start_agent() {
  rm -rf "$WORK/spool"
  $RUNNER "$BIN/anoomark-agent" -c "$WORK/agent.toml" >>"$WORK/agent.log" 2>&1 &
  AGENT=$!
  PIDS+=("$AGENT")
}
stop_agent() { kill "$AGENT" 2>/dev/null || true; wait "$AGENT" 2>/dev/null || true; }

$RUNNER "$BIN/anoomark" emulate --listen "127.0.0.1:$PRN" --out "$WORK/printed" 2>"$WORK/printer.log" &
PIDS+=("$!")
sleep 0.5

# 2. Cold start ------------------------------------------------------------
READY=() FIRST=()
for r in $(seq 1 "$COLD"); do
  before=$(printed)
  t0=$(now_us)
  start_agent
  until healthy; do
    kill -0 "$AGENT" 2>/dev/null || { cat "$WORK/agent.log" >&2; exit 1; }
    sleep 0.001
  done
  t1=$(now_us)
  curl -sf -o /dev/null -H "$AUTH" -H 'Content-Type: application/json' -d "$(job "$r")" "$API/v1/jobs"
  wait_printed $((before + 1))
  t2=$(now_us)
  READY+=($(( (t1 - t0) / 100 ))) FIRST+=($(( (t2 - t0) / 100 )))   # tenths of a ms
  stop_agent
done
stats() { # median and max of tenths of a ms, printed in ms
  printf '%s\n' "$@" | sort -n | awk '{a[NR]=$1} END {
    m = (NR % 2) ? a[(NR+1)/2] : (a[NR/2] + a[NR/2+1]) / 2
    printf "%.1f %.1f", m/10, a[NR]/10 }'
}
read -r READY_MED READY_MAX <<<"$(stats "${READY[@]}")"
read -r FIRST_MED FIRST_MAX <<<"$(stats "${FIRST[@]}")"

# 3 + 4. Memory and throughput ----------------------------------------------
start_agent
until healthy; do sleep 0.01; done
sleep 1
IDLE_RSS=$(kib VmRSS "$AGENT")

run_load() { # $1 = jobs in flight; sets LOAD="accept_per_s labels_per_s cpu_ms_per_1000"
  local par=$1 base cfg c0 t0 t1 t2 c1
  base=$(printed)
  cfg="$WORK/load-$par.curl"
  mkdir -p "$WORK/bodies-$par"
  : > "$cfg"
  for i in $(seq 1 "$JOBS"); do
    job $((par * 100000 + i)) > "$WORK/bodies-$par/$i.json"
    {
      echo "url = \"$API/v1/jobs\""
      echo "header = \"$AUTH\""
      echo 'header = "Content-Type: application/json"'
      echo "data = \"@$WORK/bodies-$par/$i.json\""
      echo 'output = "/dev/null"'
      echo 'fail'
      [ "$i" -lt "$JOBS" ] && echo 'next'
    } >> "$cfg"
  done
  local extra=()
  [ "$par" -gt 1 ] && extra=(--parallel --parallel-max "$par")
  c0=$(cpu_ticks "$AGENT")
  t0=$(now_us)
  curl -sS "${extra[@]}" -K "$cfg"
  t1=$(now_us)
  wait_printed $((base + JOBS))
  t2=$(now_us)
  c1=$(cpu_ticks "$AGENT")
  LOAD=$(awk -v n="$JOBS" -v a=$((t1 - t0)) -v d=$((t2 - t0)) -v c=$((c1 - c0)) -v hz="$CLK" 'BEGIN {
    printf "%.0f %.0f %.0f", n / (a / 1e6), n / (d / 1e6), (c * 1000 / hz) * 1000 / n }')
}
run_load 1
read -r SEQ_ACCEPT SEQ_E2E SEQ_CPU <<<"$LOAD"
run_load 8
read -r PAR_ACCEPT PAR_E2E PAR_CPU <<<"$LOAD"
LOAD_RSS=$(kib VmRSS "$AGENT")
PEAK_RSS=$(kib VmHWM "$AGENT")
TOTAL=$(printed)
stop_agent

# 1. Size --------------------------------------------------------------------
size() { stat -c %s "$1"; }
AGENT_B=$(size "$BIN/anoomark-agent")
CLI_B=$(size "$BIN/anoomark")
CG=/sys/fs/cgroup$(awk -F: '$1 == "0" {print $3}' /proc/self/cgroup 2>/dev/null)
MEM_LIMIT=$(cat "$CG/memory.max" 2>/dev/null || echo "?")
CPU_LIMIT=$(cat "$CG/cpu.max" 2>/dev/null || echo "?")
CPU_MODEL=$(awk -F': ' '/^model name/ {print $2; exit}' /proc/cpuinfo)
if [ -z "$CPU_MODEL" ]; then # Arm: name the core from its part number
  part=$(awk -F': ' '/^CPU part/ {print $2; exit}' /proc/cpuinfo)
  case $part in
    0xd03) CPU_MODEL="Cortex-A53" ;; 0xd04) CPU_MODEL="Cortex-A35" ;; 0xd05) CPU_MODEL="Cortex-A55" ;;
    0xd07) CPU_MODEL="Cortex-A57" ;; 0xd08) CPU_MODEL="Cortex-A72" ;; 0xd0b) CPU_MODEL="Cortex-A76" ;;
    0xd0c) CPU_MODEL="Neoverse N1" ;; 0xd40) CPU_MODEL="Neoverse V1" ;; 0xd49) CPU_MODEL="Neoverse N2" ;;
    0xd4f) CPU_MODEL="Neoverse V2" ;; 0xd84) CPU_MODEL="Neoverse V3" ;; 0xd8e) CPU_MODEL="Neoverse N3" ;;
    *) CPU_MODEL="Arm part ${part:-unknown}" ;;
  esac
fi

cat <<EOF
machine:            $(uname -m), $(nproc) CPU(s)${CPU_MODEL:+, $CPU_MODEL}${RUNNER:+ (binaries run under $RUNNER)}
cgroup limits:      memory.max=$MEM_LIMIT cpu.max=$CPU_LIMIT
anoomark-agent:     $AGENT_B bytes
anoomark (CLI):     $CLI_B bytes
cold start ready:   median ${READY_MED} ms, max ${READY_MAX} ms (${COLD} runs, process start to /healthz 200)
cold first label:   median ${FIRST_MED} ms, max ${FIRST_MAX} ms (process start to first label printed)
agent RSS idle:     ${IDLE_RSS} KiB
agent RSS loaded:   ${LOAD_RSS} KiB after $((2 * JOBS)) jobs (peak ${PEAK_RSS} KiB)
sequential:         ${SEQ_ACCEPT} jobs/s accepted, ${SEQ_E2E} labels/s printed, ${SEQ_CPU} ms agent CPU per 1000 labels
8 in flight:        ${PAR_ACCEPT} jobs/s accepted, ${PAR_E2E} labels/s printed, ${PAR_CPU} ms agent CPU per 1000 labels
printed:            ${TOTAL} labels
EOF

if [ -n "$OUT" ]; then
  cat > "$OUT" <<EOF
{"arch":"$(uname -m)","cpus":$(nproc),"cpu_model":"${CPU_MODEL}","runner":"${RUNNER}",
 "cgroup_memory_max":"$MEM_LIMIT","cgroup_cpu_max":"$CPU_LIMIT",
 "agent_bytes":$AGENT_B,"cli_bytes":$CLI_B,"jobs":$JOBS,"cold_runs":$COLD,
 "cold_ready_ms_median":$READY_MED,"cold_ready_ms_max":$READY_MAX,
 "cold_first_label_ms_median":$FIRST_MED,"cold_first_label_ms_max":$FIRST_MAX,
 "rss_idle_kib":$IDLE_RSS,"rss_loaded_kib":$LOAD_RSS,"rss_peak_kib":$PEAK_RSS,
 "seq_accept_per_s":$SEQ_ACCEPT,"seq_labels_per_s":$SEQ_E2E,"seq_cpu_ms_per_1000":$SEQ_CPU,
 "par8_accept_per_s":$PAR_ACCEPT,"par8_labels_per_s":$PAR_E2E,"par8_cpu_ms_per_1000":$PAR_CPU,
 "printed":$TOTAL}
EOF
fi
test "$TOTAL" -ge $((COLD + 2 * JOBS))
