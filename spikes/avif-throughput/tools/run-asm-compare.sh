#!/bin/bash
# Same small matrix and throughput runs with and without rav1e assembly.
set -eu
S=/tmp/claude-1000/s/897977967926/scratchpad
cd "$S"
for B in target target-noasm; do
  ONLY=phone SIZES=256,512 SPEEDS=6,8 QUALS=60 WQUALS= "$B/release/avif-throughput" matrix images "asm-$B.csv" 2>/dev/null
  for W in 1 12; do
    echo -n "build=$B " >> asm-compare.txt
    ONLY=phone "$B/release/avif-throughput" throughput images "$W" $(( W * 20 )) 256,512 avif:6:60 >> asm-compare.txt
  done
done
echo done
