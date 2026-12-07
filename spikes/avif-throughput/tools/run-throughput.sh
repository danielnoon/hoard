#!/bin/bash
# Throughput sweep: one process per (config, workers) so peak RSS is per run.
# Usage: run-throughput.sh <binary> <out-file> <ladder> <codec> [<ladder> <codec> ...]
set -eu
S=/tmp/claude-1000/s/897977967926/scratchpad
BIN=$1; OUT=$2; shift 2
cd "$S"
while [ $# -ge 2 ]; do
  LADDER=$1; CODEC=$2; shift 2
  for W in 1 2 4 6 8 12; do
    R=$(( W * 3 )); [ $R -lt 3 ] && R=3
    echo "load_before=$(cut -d' ' -f1 /proc/loadavg)" | tr '\n' ' ' >> "$OUT"
    "$BIN" throughput images "$W" "$R" "$LADDER" "$CODEC" >> "$OUT"
  done
done
echo done
