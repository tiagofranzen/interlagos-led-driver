#!/usr/bin/env bash
# One-time (or recovery) install over USB: bootloader + application together.
# Put the board in BOOTSEL mode (hold BOOTSEL while plugging in). After this, updates can go over WiFi (scripts/ota.sh).
set -euo pipefail
cd "$(dirname "$0")/.."
scripts/build.sh all
# One contiguous image from 0x10000000: bootloader, erased (0xFF) swap state at 0x10006000, then the
# application at 0x10007000. Do NOT give mkuf2.py separate pieces with gaps: the RP2040 BOOTSEL loader
# silently dropped the blocks after the gap (the board then booted into erased flash).
python3 - <<'PY'
b = open("build/bootloader.bin", "rb").read()
a = open("build/app.bin", "rb").read()
assert len(b) <= 0x6000
open("build/first-flash.bin", "wb").write(b.ljust(0x7000, b"\xff") + a)
PY
python3 scripts/mkuf2.py build/first-flash.uf2 0x10000000:build/first-flash.bin
scripts/usb-copy.sh build/first-flash.uf2
