#!/bin/sh
# Runs the spike inside the GNOME 51 runtime with Wayland and the GPU. Extra arguments
# go to the spike, e.g. ./run.sh --items 1000000. Numbers are appended to grid-spike.log.
set -eu
DIR=$(cd "$(dirname "$0")" && pwd)
exec flatpak run --socket=wayland --socket=fallback-x11 --device=dri --share=ipc \
  --socket=session-bus --filesystem="$DIR" --env=GRID_SPIKE_LOG="$DIR/grid-spike.log" \
  --command="$DIR/target/release/grid-spike" --system runtime/org.gnome.Platform/x86_64/51 "$@"
