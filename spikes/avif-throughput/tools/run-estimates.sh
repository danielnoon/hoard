#!/bin/bash
cd /tmp/claude-1000/s/897977967926/scratchpad
E="python3 -I tools/estimate.py matrix.csv"
for cfg in "avif 6 60 256,512" "avif 8 60 256,512" "avif 6 70 256,512" "avif 8 70 256,512" "avif 10 60 256,512" "avif 4 60 256,512" "webp 4 50 256,512" "webp 4 60 256,512" "avif 6 60 384,768" "avif 8 60 384,768" "avif 6 60 256,512,1600" "avif 8 60 256,512,1600" "avif 6 60 256,1024" "webp 4 50 256,512,1600"; do
  echo "== $cfg"
  $E $cfg | tail -1
done
echo "== per-source avif 6 60 256,512"
$E avif 6 60 256,512
echo "== per-source webp 4 50 256,512"
$E webp 4 50 256,512
