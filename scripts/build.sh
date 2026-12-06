#!/usr/bin/env bash
# Build the bootloader and the application and cut them into raw binaries in build/.
#   build/bootloader.bin   goes to 0x10000000 (boot2 + bootloader)
#   build/app.bin          goes to 0x10007000 (the application; this is what OTA sends)
# Needs: rustup target thumbv6m-none-eabi and the llvm-tools component (rustup component add llvm-tools).
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"

# Slot sizes: keep in step with firmware/memory.x.
ACTIVE_START=$((0x10007000))
ACTIVE_SIZE=$((640 * 1024))

objcopy="$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | sed -n 's/^host: //p')/bin/rust-objcopy"
[ -x "$objcopy" ] || { echo "rust-objcopy missing: run 'rustup component add llvm-tools'" >&2; exit 1; }
mkdir -p build

what="${1:-all}"
if [ "$what" = all ] || [ "$what" = bootloader ]; then
  (cd bootloader && cargo build --release)
  "$objcopy" -O binary bootloader/target/thumbv6m-none-eabi/release/interlagos-bootloader build/bootloader.bin
fi
if [ "$what" = all ] || [ "$what" = app ]; then
  (cd firmware && cargo build --release)
  # The application ELF also carries a copy of boot2 (at 0x10000000): leave it out, the
  # binary must start with the vector table at 0x10007000.
  "$objcopy" -O binary -R .boot2 firmware/target/thumbv6m-none-eabi/release/interlagos-led-driver build/app.bin
fi
if [ -f build/app.bin ]; then
  python3 - "$ACTIVE_START" "$ACTIVE_SIZE" <<'PY'
import struct, sys
start, size = int(sys.argv[1]), int(sys.argv[2])
d = open("build/app.bin", "rb").read()
sp, reset = struct.unpack("<II", d[:8])
assert 0x20000000 <= sp <= 0x20042000, f"bad initial stack pointer {sp:#x}"
assert start <= (reset & ~1) < start + size, f"reset vector {reset:#x} is not in the active slot"
assert len(d) <= size - 4096, f"app.bin is {len(d)} bytes, slot holds {size - 4096}"
print(f"app.bin: {len(d)} bytes ({len(d) * 100 // size}% of the {size // 1024} KB slot)")
PY
fi
[ -f build/bootloader.bin ] && echo "bootloader.bin: $(stat -c %s build/bootloader.bin) bytes (limit 24576)"
exit 0
