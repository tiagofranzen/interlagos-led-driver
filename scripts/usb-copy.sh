#!/usr/bin/env bash
# Copy a UF2 file onto the board's RPI-RP2 drive (BOOTSEL mode).
set -euo pipefail
dir="$(findmnt -rn -S LABEL=RPI-RP2 -o TARGET 2>/dev/null | head -1 || true)"
[ -n "$dir" ] || { echo "No RPI-RP2 drive: hold BOOTSEL while plugging the board in." >&2; exit 1; }
cp "$1" "$dir/" && sync
echo "Copied $1 to $dir. The board restarts by itself."
