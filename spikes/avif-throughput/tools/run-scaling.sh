#!/bin/bash
# Scaling check with a single source type (ONLY filter), longer runs.
set -eu
S=/tmp/claude-1000/s/897977967926/scratchpad
BIN=$1; OUT=$2; ONLY_PAT=$3; LADDER=$4; CODEC=$5
cd "$S"
for W in 1 2 4 6 8 12; do
  R=$(( W * 20 ))
  echo -n "only=$ONLY_PAT load_before=$(cut -d' ' -f1 /proc/loadavg) " >> "$OUT"
  ONLY=$ONLY_PAT "$BIN" throughput images "$W" "$R" "$LADDER" "$CODEC" >> "$OUT"
done
echo done
