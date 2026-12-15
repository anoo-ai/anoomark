#!/usr/bin/env bash
# End-to-end D365 demo with no ERP and no printer:
# printer emulator <- AnooMark agent <- simulated D365 requests.
# Run from the repository root:  bash examples/d365/demo.sh
set -euo pipefail

# Set ANOOMARK_BIN to a directory with prebuilt binaries (for example an
# unpacked release archive) to skip the build.
if [ -n "${ANOOMARK_BIN:-}" ]; then
  BIN=$ANOOMARK_BIN
else
  cargo build -q --release -p anoomark-cli -p anoomark-agent
  BIN=target/release
fi
WORK=$(mktemp -d)
export ANOOMARK_SECRET=demo-secret

"$BIN/anoomark" emulate --listen 127.0.0.1:19100 --out "$WORK/printed" 2>"$WORK/printer.log" &
EMU=$!
sed -e 's/127.0.0.1:9100/127.0.0.1:19100/' -e 's/127.0.0.1:8080/127.0.0.1:18080/' \
    -e "s#^spool_dir = \"spool\"#spool_dir = \"$WORK/spool\"#" examples/agent.toml > "$WORK/agent.toml"
"$BIN/anoomark-agent" -c "$WORK/agent.toml" >"$WORK/agent.log" 2>&1 &
AGENT=$!
trap 'kill $EMU $AGENT 2>/dev/null || true' EXIT

for _ in $(seq 1 50); do
  curl -sf http://127.0.0.1:18080/healthz >/dev/null && break
  sleep 0.2
done

URL=http://127.0.0.1:18080/v1/connectors/d365/print
echo "== ZPL layout (D365 merges fields, sends base64 ZPL)"
"$BIN/anoomark" d365 simulate --url "$URL" --printer DOCK-01 \
  --layout examples/d365/license-plate.zpl \
  --field LicensePlateId=LP-000123 --field ItemId=HB-M8-40 --field Qty=500 --field WarehouseId=WH-24

echo "== Variables layout (D365 sends fields, AnooMark template renders)"
"$BIN/anoomark" d365 simulate --url "$URL" --printer DOCK-01 \
  --layout examples/d365/license-plate.variables.json \
  --field "ItemName=Hex Bolt M8 x 40" --field ItemId=HB-M8-40 --field GTIN=09506000134352 \
  --field LicensePlateId=LP-000124 --field BatchId=B77

for _ in $(seq 1 50); do
  [ "$(ls "$WORK/printed"/*.svg 2>/dev/null | wc -l)" -ge 2 ] && break
  sleep 0.2
done
echo "== Printer status"
curl -s -H "Authorization: Bearer $ANOOMARK_SECRET" http://127.0.0.1:18080/v1/printers; echo
echo "== Printed labels"
ls -1 "$WORK/printed"
test "$(ls "$WORK/printed"/*.svg | wc -l)" -eq 2
echo "OK: open the .svg files in $WORK/printed to see the labels"
