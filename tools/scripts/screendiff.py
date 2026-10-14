"""Compare two screenshots pixel by pixel (the visual oracle, DECISIONS D155).

    python -I tools/scripts/screendiff.py A.png B.png [--diff OUT.png] [--tol N]

A pixel matches when every channel differs by at most --tol (default 0: exact). Prints the mismatch percentage
(pixels over the tolerance), the mean absolute channel difference and the largest one; --diff writes an image: matching
pixels as a dimmed grey copy of A, mismatching ones red (brighter = larger difference).

Pure Python (no Pillow): 8-bit RGB / RGBA / grey PNGs, non-interlaced.
"""
import argparse
import struct
import sys
import zlib
from pathlib import Path


def read_png(path):
    data = Path(path).read_bytes()
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise SystemExit(f"{path}: not a PNG")
    pos, idat, w = 8, [], None
    while pos < len(data):
        n, kind = struct.unpack(">I4s", data[pos:pos + 8])
        body = data[pos + 8:pos + 8 + n]
        pos += 12 + n
        if kind == b"IHDR":
            w, h, depth, ctype, _, _, interlace = struct.unpack(">IIBBBBB", body)
            if depth != 8 or interlace:
                raise SystemExit(f"{path}: only 8-bit non-interlaced PNGs")
            ch = {0: 1, 2: 3, 4: 2, 6: 4}[ctype]
        elif kind == b"IDAT":
            idat.append(body)
        elif kind == b"IEND":
            break
    raw = zlib.decompress(b"".join(idat))
    stride = w * ch
    out = bytearray(w * h * 3)
    prev = bytearray(stride)
    i = 0
    for y in range(h):
        f = raw[i]
        line = bytearray(raw[i + 1:i + 1 + stride])
        i += 1 + stride
        if f == 1:
            for x in range(ch, stride):
                line[x] = (line[x] + line[x - ch]) & 255
        elif f == 2:
            for x in range(stride):
                line[x] = (line[x] + prev[x]) & 255
        elif f == 3:
            for x in range(stride):
                a = line[x - ch] if x >= ch else 0
                line[x] = (line[x] + ((a + prev[x]) >> 1)) & 255
        elif f == 4:
            for x in range(stride):
                a = line[x - ch] if x >= ch else 0
                b = prev[x]
                c = prev[x - ch] if x >= ch else 0
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                pr = a if pa <= pb and pa <= pc else (b if pb <= pc else c)
                line[x] = (line[x] + pr) & 255
        prev = line
        o = y * w * 3
        if ch == 3:
            out[o:o + w * 3] = line
        elif ch == 4:
            out[o:o + w * 3] = bytes(b for k in range(0, stride, 4) for b in line[k:k + 3])
        else:
            out[o:o + w * 3] = bytes(line[x * ch] for x in range(w) for _ in range(3))
    return w, h, out


def write_png(path, w, h, rgb):
    raw = b"".join(b"\x00" + bytes(rgb[y * w * 3:(y + 1) * w * 3]) for y in range(h))

    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body) & 0xFFFFFFFF)

    Path(path).parent.mkdir(parents=True, exist_ok=True)
    Path(path).write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
                           + chunk(b"IDAT", zlib.compress(raw, 6)) + chunk(b"IEND", b""))


def compare(a_path, b_path, diff_path=None, tol=0, masks=()):
    """masks: (x0, y0, x1, y1) pixel boxes (inclusive) left out of the comparison (the diff shows them grey)."""
    wa, ha, a = read_png(a_path)
    wb, hb, b = read_png(b_path)
    if (wa, ha) != (wb, hb):
        raise SystemExit(f"size differs: {a_path} {wa}x{ha}, {b_path} {wb}x{hb}")
    n = wa * ha
    bad = 0
    total = 0
    worst = 0
    diff = bytearray(n * 3) if diff_path else None
    bad_px = []
    for p in range(n):
        o = p * 3
        x, y = p % wa, p // wa
        if any(x0 <= x <= x1 and y0 <= y <= y1 for x0, y0, x1, y1 in masks):
            if diff is not None:
                diff[o] = diff[o + 1] = diff[o + 2] = (a[o] + a[o + 1] + a[o + 2]) // 9
            continue
        d0, d1, d2 = abs(a[o] - b[o]), abs(a[o + 1] - b[o + 1]), abs(a[o + 2] - b[o + 2])
        m = max(d0, d1, d2)
        total += d0 + d1 + d2
        if m > worst:
            worst = m
        if m > tol:
            bad += 1
            bad_px.append(p)
            if diff is not None:
                diff[o] = min(255, 96 + m * 2)
        elif diff is not None:
            g = (a[o] + a[o + 1] + a[o + 2]) // 9
            diff[o] = diff[o + 1] = diff[o + 2] = g
    if diff_path:
        write_png(diff_path, wa, ha, diff)
    return {"mismatch": 100.0 * bad / n, "mean": total / (3 * n), "max": worst, "pixels": bad, "boxes": clusters(bad_px, wa)}


def clusters(pixels, w, gap=6):
    """Bounding boxes (x0, y0, x1, y1, count) of the mismatching pixels, merged when closer than `gap`, largest first."""
    cells = {}
    for p in pixels:
        cells.setdefault((p % w // gap, p // w // gap), []).append(p)
    seen, out = set(), []
    for start in cells:
        if start in seen:
            continue
        stack, members = [start], []
        seen.add(start)
        while stack:
            c = stack.pop()
            members.append(c)
            for dx in (-1, 0, 1):
                for dy in (-1, 0, 1):
                    n = (c[0] + dx, c[1] + dy)
                    if n in cells and n not in seen:
                        seen.add(n)
                        stack.append(n)
        px = [p for c in members for p in cells[c]]
        xs, ys = [p % w for p in px], [p // w for p in px]
        out.append((min(xs), min(ys), max(xs), max(ys), len(px)))
    out.sort(key=lambda b: -b[4])
    return out


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("a")
    ap.add_argument("b")
    ap.add_argument("--diff")
    ap.add_argument("--tol", type=int, default=0)
    args = ap.parse_args()
    r = compare(args.a, args.b, args.diff, args.tol)
    print(f"mismatch {r['mismatch']:.3f}% (tol {args.tol}), mean abs diff {r['mean']:.3f}, max {r['max']}")
    for b in r["boxes"][:12]:
        print(f"  box x {b[0]}-{b[2]} y {b[1]}-{b[3]}: {b[4]} pixels")


if __name__ == "__main__":
    sys.exit(main())
