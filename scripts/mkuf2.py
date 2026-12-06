#!/usr/bin/env python3
"""Build a UF2 file for the RP2040 from raw binaries.

usage: mkuf2.py OUT.uf2 ADDRESS:FILE [ADDRESS:FILE ...]
       mkuf2.py out.uf2 0x10000000:bootloader.bin 0x10007000:app.bin
"""
import struct
import sys

FAMILY_RP2040 = 0xE48BFF56
PAYLOAD = 256


def main() -> None:
    if len(sys.argv) < 3:
        sys.exit(__doc__)
    chunks = []
    for spec in sys.argv[2:]:
        addr, path = spec.split(":", 1)
        data = open(path, "rb").read()
        data += b"\xff" * (-len(data) % PAYLOAD)
        base = int(addr, 0)
        chunks += [(base + i, data[i:i + PAYLOAD]) for i in range(0, len(data), PAYLOAD)]
    chunks.sort()
    out = bytearray()
    for n, (addr, payload) in enumerate(chunks):
        block = struct.pack("<IIIIIIII", 0x0A324655, 0x9E5D5157, 0x2000, addr, PAYLOAD, n, len(chunks), FAMILY_RP2040)
        out += block + payload + b"\x00" * (476 - PAYLOAD) + struct.pack("<I", 0x0AB16F30)
    open(sys.argv[1], "wb").write(out)
    print(f"{sys.argv[1]}: {len(chunks)} blocks, {len(out)} bytes")


main()
