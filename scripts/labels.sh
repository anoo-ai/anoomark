#!/usr/bin/env bash
# Regenerate the ZPL and SVG previews of the real-world label set.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build -q -p anoomark-cli
bin=target/debug/anoomark
for data in examples/labels/*.data.json; do
  t=${data%.data.json}
  "$bin" compile "$t.json" -d "$data" -o "$t.zpl"
  "$bin" preview "$t.zpl" -o "$t.svg"
done
