#!/usr/bin/env bash
# Cargo runner for the firmware (see firmware/.cargo/config.toml): `cargo run --release`.
#   OTA_HOST=<pico-ip> cargo run --release   updates over WiFi
#   cargo run --release                      updates over USB (board in BOOTSEL mode); keeps the bootloader
# Argument: path of the built ELF.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
elf="$1"
objcopy="$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | sed -n 's/^host: //p')/bin/rust-objcopy"
mkdir -p build
"$objcopy" -O binary -R .boot2 "$elf" build/app.bin
if [ -n "${OTA_HOST:-}" ]; then
  cd sender && cargo run --quiet --release --bin ota -- "$OTA_HOST" ../build/app.bin
else
  # Only the application: the bootloader and its state stay as they are.
  python3 scripts/mkuf2.py build/app.uf2 0x10007000:build/app.bin
  scripts/usb-copy.sh build/app.uf2
fi
