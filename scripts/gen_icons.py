"""Generates the OpenDesk icon (accent rounded square with a 3x3 grid of keys) with the stdlib only.
Outputs assets/icon-256.png, assets/opendesk.ico and assets/tray-32.rgba (raw RGBA)."""
import struct, zlib, os

ACCENT = (0x3B, 0x8C, 0xFF)
INK = (0x0B, 0x0C, 0x0E)


def rrect_cov(x, y, x0, y0, x1, y1, r):
    # coverage of a point inside a rounded rect (signed distance, hard edge; supersampled by caller)
    cx = min(max(x, x0 + r), x1 - r)
    cy = min(max(y, y0 + r), y1 - r)
    return (x - cx) ** 2 + (y - cy) ** 2 <= r * r and x0 <= x <= x1 and y0 <= y <= y1


def render(size):
    ss = 4
    px = bytearray()
    for j in range(size):
        for i in range(size):
            a_acc = 0
            ink_acc = 0
            for sj in range(ss):
                for si in range(ss):
                    x = (i + (si + 0.5) / ss) / size
                    y = (j + (sj + 0.5) / ss) / size
                    if rrect_cov(x, y, 0.04, 0.04, 0.96, 0.96, 0.22):
                        a_acc += 1
                        # 3x3 grid of keys
                        for gy in range(3):
                            for gx in range(3):
                                kx0 = 0.2 + gx * 0.2
                                ky0 = 0.2 + gy * 0.2
                                if rrect_cov(x, y, kx0, ky0, kx0 + 0.16, ky0 + 0.16, 0.04):
                                    ink_acc += 1
            n = ss * ss
            a = a_acc / n
            k = ink_acc / max(a_acc, 1) if a_acc else 0
            r = ACCENT[0] * (1 - k) + INK[0] * k
            g = ACCENT[1] * (1 - k) + INK[1] * k
            b = ACCENT[2] * (1 - k) + INK[2] * k
            px += bytes((int(r), int(g), int(b), int(a * 255)))
    return bytes(px)


def png(size, rgba):
    raw = b"".join(b"\x00" + rgba[y * size * 4:(y + 1) * size * 4] for y in range(size))
    def chunk(t, d):
        c = struct.pack(">I", len(d)) + t + d
        return c + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")


def ico(entries):
    out = struct.pack("<HHH", 0, 1, len(entries))
    off = 6 + 16 * len(entries)
    body = b""
    for size, data in entries:
        out += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(data), off + len(body))
        body += data
    return out + body


here = os.path.dirname(os.path.abspath(__file__))
assets = os.path.join(here, "..", "assets")
os.makedirs(assets, exist_ok=True)
p256 = png(256, render(256))
open(os.path.join(assets, "icon-256.png"), "wb").write(p256)
open(os.path.join(assets, "tray-32.rgba"), "wb").write(render(32))
open(os.path.join(assets, "opendesk.ico"), "wb").write(ico([(256, p256), (48, png(48, render(48))), (32, png(32, render(32))), (16, png(16, render(16)))]))
print("ok")
