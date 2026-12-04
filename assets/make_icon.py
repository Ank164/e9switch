"""Generate assets/e9.ico: white "E9" on a rounded blue square.

No dependencies; writes 32-bit BMP icon entries. Run: python make_icon.py
"""
import os
import struct

GLYPHS = {
    "E": ["11111", "10000", "10000", "11110", "10000", "10000", "11111"],
    "9": ["01110", "10001", "10001", "01111", "00001", "00010", "01100"],
}
BG = (0x1E, 0x6F, 0xD9)  # blue
FG = (0xFF, 0xFF, 0xFF)
SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]


def render(size):
    """Return rows (top to bottom) of (r, g, b, a) pixels."""
    text = ["".join(GLYPHS[c][row] + ("0" if i == 0 else "") for i, c in enumerate("E9")) for row in range(7)]
    cols, rows = len(text[0]), len(text)
    scale = max(1, int(size * 0.72) // cols)
    tw, th = cols * scale, rows * scale
    ox, oy = (size - tw) // 2, (size - th) // 2
    radius = max(2, size // 5)
    px = []
    for y in range(size):
        row = []
        for x in range(size):
            # Rounded-square mask.
            cx = min(max(x, radius), size - 1 - radius)
            cy = min(max(y, radius), size - 1 - radius)
            inside = (x - cx) ** 2 + (y - cy) ** 2 <= radius * radius
            if not inside:
                row.append((0, 0, 0, 0))
                continue
            gx, gy = (x - ox), (y - oy)
            on = 0 <= gx < tw and 0 <= gy < th and text[gy // scale][gx // scale] == "1"
            row.append(FG + (255,) if on else BG + (255,))
        px.append(row)
    return px


def bmp_entry(size):
    px = render(size)
    header = struct.pack("<IiiHHIIiiII", 40, size, size * 2, 1, 32, 0, 0, 0, 0, 0, 0)
    xor = b"".join(bytes((b, g, r, a)) for row in reversed(px) for (r, g, b, a) in row)
    mask_row = ((size + 31) // 32) * 4
    and_mask = b"".join(
        bytes(
            sum((1 << (7 - bit)) for bit in range(8) if (i * 8 + bit) < size and row[i * 8 + bit][3] == 0)
            for i in range(mask_row)
        )
        for row in reversed(px)
    )
    return header + xor + and_mask


def main():
    entries = [bmp_entry(s) for s in SIZES]
    out = struct.pack("<HHH", 0, 1, len(SIZES))
    offset = 6 + 16 * len(SIZES)
    for s, data in zip(SIZES, entries):
        out += struct.pack("<BBBBHHII", s % 256, s % 256, 0, 0, 1, 32, len(data), offset)
        offset += len(data)
    out += b"".join(entries)
    path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "e9.ico")
    with open(path, "wb") as f:
        f.write(out)
    print(f"wrote {path} ({len(out)} bytes)")


if __name__ == "__main__":
    main()
