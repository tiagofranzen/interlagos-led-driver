#!/usr/bin/env bash
# Update the application over WiFi: scripts/ota.sh <pico-ip>
# Builds the application, sends it, and the board installs it and restarts (about 20 s for the swap).
set -euo pipefail
cd "$(dirname "$0")/.."
[ $# -ge 1 ] || { echo "usage: scripts/ota.sh <pico-ip>" >&2; exit 2; }
scripts/build.sh app
cd sender && PATH="$HOME/.cargo/bin:$PATH" cargo run --quiet --release --bin ota -- "$1" ../build/app.bin
