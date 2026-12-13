"""Turns a raw `shot` of the debug driver into a PNG and fails unless its middle shows a dark model on light paper.

Usage: release-shot.py SHOT.raw OUT.png
"""

import struct
import sys
import zlib

raw = open(sys.argv[1], "rb").read()
width, height = struct.unpack("<II", raw[:8])
pixels = raw[8:]
if width == 0 or height == 0 or len(pixels) != width * height * 4:
    sys.exit(f"The shot is {width} x {height} with {len(pixels)} bytes of pixels.")

stride = width * 4
rows = b"".join(b"\0" + pixels[y * stride : (y + 1) * stride] for y in range(height))


def chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))


with open(sys.argv[2], "wb") as png:
    png.write(b"\x89PNG\r\n\x1a\n")
    png.write(chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)))
    png.write(chunk(b"IDAT", zlib.compress(rows, 6)))
    png.write(chunk(b"IEND", b""))

samples = [
    0.299 * pixels[i] + 0.587 * pixels[i + 1] + 0.114 * pixels[i + 2]
    for y in range(height * 3 // 10, height * 7 // 10, 2)
    for x in range(width * 35 // 100, width * 75 // 100, 2)
    for i in [y * stride + x * 4]
]
dark = sum(luminance < 110 for luminance in samples) / len(samples)
light = sum(luminance > 170 for luminance in samples) / len(samples)
print(f"{width} x {height}, the middle is {dark:.1%} dark and {light:.1%} light.")
if not 0.03 <= dark <= 0.5 or light < 0.5:
    sys.exit("The middle of the shot is not a dark model on the light paper background.")
