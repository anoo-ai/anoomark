#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only
# Copyright (c) 2026 ANOO Intelligence, LLC
#
# Recovery drill with the real programs and an EMULATED printer: kill the
# agent with jobs waiting, change versions, damage a template, restore it.
# Run from the repository root:  bash scripts/recovery-drill.sh
#
# ANOOMARK_BIN      folder with the programs to test (default: builds them)
# ANOOMARK_OLD_BIN  folder with an earlier release; the site's data is then
#                   written by that release and upgraded, as at a customer
set -euo pipefail

if [ -n "${ANOOMARK_BIN:-}" ]; then
  BIN=$(cd "$ANOOMARK_BIN" && pwd)
else
  cargo build -q --release -p anoomark-cli -p anoomark-agent
  BIN=$PWD/target/release
fi
OLD=$BIN
[ -z "${ANOOMARK_OLD_BIN:-}" ] || OLD=$(cd "$ANOOMARK_OLD_BIN" && pwd)
TEMPLATE=$PWD/examples/labels/warehouse-location.json
W=$(mktemp -d)
AGENT=""; EMU=""
cleanup() { [ -z "$AGENT" ] || kill -9 "$AGENT" 2>/dev/null || true; [ -z "$EMU" ] || kill "$EMU" 2>/dev/null || true; rm -rf "$W"; }
trap cleanup EXIT
cd "$W"

URL=http://127.0.0.1:18081
count() { find "$1" -maxdepth 1 -name "$2" 2>/dev/null | wc -l; }
fail() { echo "FAIL: $1"; cat agent.log 2>/dev/null; exit 1; }
ok() { echo "ok: $1"; }

for u in priya sam; do "$BIN/anoomark-agent" new-token --user $u > $u.token; done
token() { sed -n 2p "$1" | tr -d ' '; }
hash() { sed -n 's/^token_sha256 = "\(.*\)"/\1/p' "$1"; }
PRIYA=$(token priya.token); SAM=$(token sam.token)
cat > agent.toml <<TOML
listen = "127.0.0.1:18081"
spool_dir = "spool"
template_store = "template-store"
audit_file = "audit.jsonl"
[[users]]
name = "priya"
roles = ["edit", "print"]
token_sha256 = "$(hash priya.token)"
[[users]]
name = "sam"
roles = ["approve", "audit"]
token_sha256 = "$(hash sam.token)"
[[printers]]
name = "DOCK-01"
address = "127.0.0.1:19101"
TOML

start() { # folder with the agent
  "$1/anoomark-agent" -c agent.toml > agent.log 2>&1 &
  AGENT=$!
  for _ in $(seq 1 100); do curl -sf $URL/healthz >/dev/null && return 0; kill -0 $AGENT 2>/dev/null || return 1; sleep 0.1; done
  return 1
}
crash() { kill -9 "$AGENT"; wait "$AGENT" 2>/dev/null || true; AGENT=""; }
approve() { # template file, version
  curl -sf -X POST -H "Authorization: Bearer $PRIYA" --data-binary @"$1" -H 'Content-Type: application/json' "$URL/v1/templates/bin/versions" >/dev/null || fail "draft $2"
  curl -sf -X POST -H "Authorization: Bearer $SAM" -H 'Content-Type: application/json' -d '{}' "$URL/v1/templates/bin/versions/$2/approve" >/dev/null || fail "approve $2"
}
printing() { curl -sf -H "Authorization: Bearer $PRIYA" $URL/v1/templates/bin | python3 -c 'import json,sys
print([v["version"] for v in json.load(sys.stdin)["versions"] if v["state"]=="approved"][0])'; }

# 1. A template approved and three jobs waiting for a printer that is off.
start "$OLD" || fail "first start"
approve "$TEMPLATE" 1
for i in 1 2 3; do
  curl -sf -X POST -H "Authorization: Bearer $PRIYA" -H 'Content-Type: application/json' \
    -d "{\"printer\":\"DOCK-01\",\"zpl\":\"^XA^FO20,20^A0N,30^FDJOB-$i^FS^XZ\"}" $URL/v1/jobs >/dev/null || fail "job $i"
done
crash
[ "$(count spool "*.json")" = 3 ] || fail "three jobs on disk after kill -9"
ok "three waiting jobs are on disk after kill -9"

# 2. A new version backs the data up before it opens it.
[ ! -f backups/last-version ] || echo 0.0.1 > backups/last-version
start "$BIN" || fail "start of the new version"
[ "$(count backups "2*")" = 1 ] || fail "one automatic backup"
ok "the new version made a backup first: $(ls -d backups/2*)"

# 3. The waiting jobs print once the printer is back, in order.
"$BIN/anoomark" emulate --listen 127.0.0.1:19101 --out printed 2>emu.log & EMU=$!
for _ in $(seq 1 400); do [ "$(count printed "*.zpl")" -ge 3 ] && break; sleep 0.1; done
[ "$(cat printed/*.zpl | grep -o 'JOB-[0-9]' | tr '\n' ' ')" = "JOB-1 JOB-2 JOB-3 " ] || fail "jobs printed in order: $(ls printed)"
ok "all three jobs printed, in order, on the emulated printer"

# 4. A bad template change is undone by approving the old version again.
python3 -c 'import json,sys
t = json.load(open(sys.argv[1])); t["height_mm"] += 10; print(json.dumps(t))' "$TEMPLATE" > changed.json
approve changed.json 2
curl -sf -H "Authorization: Bearer $PRIYA" $URL/v1/templates/bin/versions/1 | python3 -c 'import json,sys
json.dump(json.load(sys.stdin)["template"], sys.stdout)' > old.json
approve old.json 3
[ "$(printing)" = 3 ] || fail "version 3 prints"
ok "a bad change was rolled back by approving the earlier content again"

# 5. A damaged template file stops the agent; a restore brings it back.
"$BIN/anoomark-agent" -c agent.toml backup > backup.out
B=$(sed -n 's/^backed up to //p' backup.out)
if "$BIN/anoomark-agent" -c agent.toml restore "$B" > restore.out 2>&1; then fail "restore ran beside a running agent"; fi
crash
echo garbage > template-store/bin/3.json
if start "$BIN"; then fail "the agent started on a damaged template"; fi
AGENT=""
"$BIN/anoomark-agent" -c agent.toml restore "$B" || fail "restore"
start "$BIN" || fail "start after the restore"
[ "$(printing)" = 3 ] || fail "version 3 prints after the restore"
[[ "$(curl -sf -H "Authorization: Bearer $SAM" $URL/v1/audit/verify)" == *'"ok":true'* ]] || fail "audit log verifies"
ls -d template-store.before-restore-* >/dev/null || fail "the damaged files were kept"
ok "a damaged template was restored; the audit log verifies; the damaged files were kept"
echo "RECOVERY DRILL PASSED (emulated printer)"
