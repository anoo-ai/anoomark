#!/usr/bin/env bash
# Live proof-of-concept smoke test: sends real-shaped D365 requests to an
# AnooMark agent, through the public HTTPS tunnel when given its URL, and
# checks every answer the way D365 would.
#
#   ANOOMARK_SECRET=... bash scripts/poc/smoke-test.sh https://poc.anoo.ai DOCK-01
#
# Set ANOOMARK_BIN to a folder with the anoomark binary (default: target/release).
set -euo pipefail

BASE=${1:?usage: smoke-test.sh <agent base url> [printer name]}
PRINTER=${2:-DOCK-01}
BIN=${ANOOMARK_BIN:-target/release}
: "${ANOOMARK_SECRET:?set ANOOMARK_SECRET to the agent secret}"
BASE=${BASE%/}
URL="$BASE/v1/connectors/d365/print"
RUN=$(date +%H%M%S)
pass=0; fail=0

check() { # name expected-status actual-status
  if [ "$2" = "$3" ]; then echo "PASS  $1 (HTTP $3)"; pass=$((pass+1));
  else echo "FAIL  $1 (expected HTTP $2, got $3)"; fail=$((fail+1)); fi
}
status() { # curl args... -> prints HTTP status only
  curl -s -o /dev/null -w '%{http_code}' --max-time 15 "$@"
}

echo "== Agent at $BASE, printer $PRINTER, run $RUN"
check "health check" 200 "$(status "$BASE/healthz")"
check "wrong secret is refused" 401 "$(status -X POST -H 'Authorization: Bearer wrong' \
  -H 'Content-Type: application/json' -d "{\"printer\":\"$PRINTER\",\"zpl\":\"^XA^XZ\"}" "$URL")"
check "unknown printer is refused" 404 "$(status -X POST -H "Authorization: Bearer $ANOOMARK_SECRET" \
  -H 'Content-Type: application/json' -d '{"printer":"NO-SUCH-PRINTER","zpl":"^XA^XZ"}' "$URL")"
check "unreplaced D365 placeholder is refused" 400 "$(status -X POST -H "Authorization: Bearer $ANOOMARK_SECRET" \
  -H 'Content-Type: application/json' -d '{"printer":"$label.printer$","zpl":"^XA^XZ"}' "$URL")"

sim() { "$BIN/anoomark" d365 simulate --url "$URL" --printer "$PRINTER" "$@" >/dev/null 2>&1; }
if sim --layout examples/d365/license-plate.zpl --field "LicensePlateId=LP-$RUN-1" \
     --field ItemId=HB-M8-40 --field Qty=500 --field WarehouseId=24; then
  check "ZPL layout label (LP-$RUN-1)" 200 200
else check "ZPL layout label (LP-$RUN-1)" 200 err; fi
if sim --layout examples/d365/license-plate.variables.json --field "ItemName=Hex Bolt M8 x 40" \
     --field ItemId=HB-M8-40 --field GTIN=09506000134352 --field "LicensePlateId=LP-$RUN-2" --field BatchId=B77; then
  check "variables layout label (LP-$RUN-2)" 200 200
else check "variables layout label (LP-$RUN-2)" 200 err; fi

sleep 3
echo "== Printer status"
curl -s --max-time 15 -H "Authorization: Bearer $ANOOMARK_SECRET" "$BASE/v1/printers"; echo
echo "== $pass passed, $fail failed. Two labels should now be on the printer: LP-$RUN-1 and LP-$RUN-2."
[ "$fail" -eq 0 ]
