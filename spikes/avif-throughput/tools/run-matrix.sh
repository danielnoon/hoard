#!/bin/bash
# Runs the single-thread matrix, sampling the load average every 30 s alongside it.
set -eu
S=/tmp/claude-1000/s/897977967926/scratchpad
cd "$S"
( while true; do echo "$(date +%T) $(cut -d' ' -f1-3 /proc/loadavg)"; sleep 30; done ) > load-matrix.log &
LP=$!
./target/release/avif-throughput matrix images matrix.csv 2> matrix.log
kill $LP
echo done
