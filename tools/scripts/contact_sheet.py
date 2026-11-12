"""contact_sheet.py - tile PNG pictures into one sheet (nearest-neighbour downscale; pure python, no Pillow).

    python -I tools/scripts/contact_sheet.py OUT.png [--cols N] [--scale K] PNG...

Writes OUT.png and OUT.txt (the tile order: row, column, file name), so a sheet without text labels still says what is where.
"""
import argparse
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import screendiff  # noqa: E402


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("out")
    ap.add_argument("pngs", nargs="+")
    ap.add_argument("--cols", type=int, default=3)
    ap.add_argument("--scale", type=int, default=4, help="downscale factor")
    ap.add_argument("--gap", type=int, default=6)
    a = ap.parse_args()
    tiles = []
    for p in a.pngs:
        w, h, rgb = screendiff.read_png(p)
        tw, th = w // a.scale, h // a.scale
        small = bytearray(tw * th * 3)
        for y in range(th):
            sy = y * a.scale
            row = rgb[sy * w * 3:(sy + 1) * w * 3]
            for x in range(tw):
                sx = x * a.scale * 3
                small[(y * tw + x) * 3:(y * tw + x) * 3 + 3] = row[sx:sx + 3]
        tiles.append((tw, th, small, Path(p).name))
    tw = max(t[0] for t in tiles)
    th = max(t[1] for t in tiles)
    cols = max(1, a.cols)
    rows = (len(tiles) + cols - 1) // cols
    W, H = cols * (tw + a.gap) + a.gap, rows * (th + a.gap) + a.gap
    sheet = bytearray(b"\x20" * (W * H * 3))
    legend = []
    for i, (w, h, small, name) in enumerate(tiles):
        r, c = divmod(i, cols)
        ox, oy = a.gap + c * (tw + a.gap), a.gap + r * (th + a.gap)
        for y in range(h):
            dst = ((oy + y) * W + ox) * 3
            sheet[dst:dst + w * 3] = small[y * w * 3:(y + 1) * w * 3]
        legend.append(f"row {r + 1} col {c + 1}: {name}")
    screendiff.write_png(a.out, W, H, sheet)
    Path(a.out).with_suffix(".txt").write_text("\n".join(legend) + "\n", encoding="utf-8")
    print(a.out, f"{W}x{H}", len(tiles), "tiles")


if __name__ == "__main__":
    main()
