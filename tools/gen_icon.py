"""生成 Luma 应用图标（纯标准库，无第三方依赖）。

用法: python tools/gen_icon.py <输出目录>
产出: icon.ico (16/32/48/64/128/256) 以及 32x32.png、128x128.png、256x256.png
图案: 深色墨底 + 暖橙圆形 + 播放三角，全部由距离场计算，不引用任何外部素材。
"""
import math
import os
import struct
import sys
import zlib

INK = (0x0B, 0x0D, 0x0F)
EMBER = (0xFF, 0x72, 0x47)
EMBER_DEEP = (0xE0, 0x4F, 0x2A)


def render(size: int) -> bytes:
    px = bytearray(size * size * 4)
    radius = size * 0.22
    cx = cy = (size - 1) / 2.0
    circle_r = size * 0.30
    tri_half = size * 0.115
    tri_x0 = cx - size * 0.055

    def cov(dist: float) -> float:
        # 1px 抗锯齿覆盖率
        return max(0.0, min(1.0, 0.5 - dist))

    for y in range(size):
        for x in range(size):
            # 圆角矩形
            dx = abs(x - cx) - (size / 2.0 - radius - 0.5)
            dy = abs(y - cy) - (size / 2.0 - radius - 0.5)
            outside = math.hypot(max(dx, 0.0), max(dy, 0.0)) + min(max(dx, dy), 0.0) - radius
            a = cov(outside)
            r, g, b = INK

            d_circle = math.hypot(x - cx, y - cy) - circle_r
            c = cov(d_circle)
            if c > 0.0:
                t = max(0.0, min(1.0, (y - (cy - circle_r)) / (2 * circle_r)))
                er = EMBER[0] + (EMBER_DEEP[0] - EMBER[0]) * t
                eg = EMBER[1] + (EMBER_DEEP[1] - EMBER[1]) * t
                eb = EMBER[2] + (EMBER_DEEP[2] - EMBER[2]) * t
                r = r + (er - r) * c
                g = g + (eg - g) * c
                b = b + (eb - b) * c

                # 播放三角（指向右）
                tx = x - tri_x0
                if 0.0 <= tx <= tri_half * 2:
                    half_h = tri_half * (1.0 - tx / (tri_half * 2))
                    d_tri = abs(y - cy) - half_h
                    tc = cov(d_tri)
                    if tc > 0.0:
                        r = r + (INK[0] - r) * tc
                        g = g + (INK[1] - g) * tc
                        b = b + (INK[2] - b) * tc

            i = (y * size + x) * 4
            px[i] = int(round(r))
            px[i + 1] = int(round(g))
            px[i + 2] = int(round(b))
            px[i + 3] = int(round(a * 255))
    return bytes(px)


def png_bytes(size: int, rgba: bytes) -> bytes:
    raw = b"".join(b"\x00" + rgba[y * size * 4:(y + 1) * size * 4] for y in range(size))

    def chunk(tag: bytes, data: bytes) -> bytes:
        return (
            struct.pack(">I", len(data))
            + tag
            + data
            + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)
        )

    ihdr = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", zlib.compress(raw, 9))
        + chunk(b"IEND", b"")
    )


def ico_bytes(images: dict) -> bytes:
    entries = []
    data = b""
    offset = 6 + 16 * len(images)
    for size in sorted(images):
        blob = images[size]
        entries.append(
            struct.pack(
                "<BBBBHHII",
                0 if size >= 256 else size,
                0 if size >= 256 else size,
                0,
                0,
                1,
                32,
                len(blob),
                offset,
            )
        )
        data += blob
        offset += len(blob)
    header = struct.pack("<HHH", 0, 1, len(images))
    return header + b"".join(entries) + data


def main() -> None:
    out_dir = sys.argv[1] if len(sys.argv) > 1 else "icons"
    os.makedirs(out_dir, exist_ok=True)
    sizes = [16, 32, 48, 64, 128, 256]
    images = {}
    for size in sizes:
        rgba = render(size)
        images[size] = png_bytes(size, rgba)
        if size in (32, 128, 256):
            with open(os.path.join(out_dir, f"{size}x{size}.png"), "wb") as fh:
                fh.write(images[size])
    with open(os.path.join(out_dir, "icon.ico"), "wb") as fh:
        fh.write(ico_bytes(images))
    print(f"icons written to {out_dir}")


if __name__ == "__main__":
    main()
