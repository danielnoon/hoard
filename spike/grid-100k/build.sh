#!/bin/sh
# Builds the spike inside the GNOME 51 SDK with its Rust extension. Run on the host
# (or anywhere `flatpak` reaches the host's installation).
set -eu
DIR=$(cd "$(dirname "$0")" && pwd)
exec flatpak run --share=network --filesystem="$DIR" --command=sh org.gnome.Sdk//51 -c \
  "cd '$DIR' && . /usr/lib/sdk/rust-stable/enable.sh && CARGO_HOME='$DIR/.cargo-home' cargo build --release"
