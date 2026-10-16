"""Zoomed side-by-side crop of a scene's two captures (the visual oracle, DECISIONS D155 / D170).

    python -I tools/scripts/screencrop.py SCENE X0 Y0 X1 Y1 [SCALE]

Writes run/screens/<scene>/crop.png: the original client's pixels, the port's, and the difference (red where they differ), the
region enlarged SCALE times (default 6, nearest neighbour), and prints the first differing pixels' values.
"""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import golden_paths  # noqa: E402
import oracle as o  # noqa: E402
import screendiff  # noqa: E402
import setup_reference as s  # noqa: E402


def main(argv):
    if len(argv) < 5:
        print(__doc__)
        return 2
    name = argv[0]
    x0, y0, x1, y1 = (int(v) for v in argv[1:5])
    scale = int(argv[5]) if len(argv) > 5 else 6
    run = s.ROOT / "run" / "screens" / name
    w, h, a = screendiff.read_png(golden_paths.find(f"screens/{name}/vanilla.png") or o.GOLDEN / "screens" / name / "vanilla.png")
    _, _, b = screendiff.read_png(run / "rust.png")
    cw, ch = x1 - x0 + 1, y1 - y0 + 1
    out_w = (cw * scale) * 3 + 8
    out = bytearray(out_w * ch * scale * 3)
    listed = 0
    for y in range(ch):
        for x in range(cw):
            o_ = ((y0 + y) * w + (x0 + x)) * 3
            pa, pb = a[o_:o_ + 3], b[o_:o_ + 3]
            d = max(abs(pa[0] - pb[0]), abs(pa[1] - pb[1]), abs(pa[2] - pb[2]))
            if d and listed < 20:
                listed += 1
                print(f"({x0 + x},{y0 + y}) vanilla {tuple(pa)} rust {tuple(pb)}")
            pd = (min(255, 96 + d * 2), 0, 0) if d else tuple(v // 3 for v in pa)
            for k, px in enumerate((pa, pb, pd)):
                for sy in range(scale):
                    for sx in range(scale):
                        q = ((y * scale + sy) * out_w + k * (cw * scale + 4) + x * scale + sx) * 3
                        out[q:q + 3] = bytes(px)
    screendiff.write_png(run / "crop.png", out_w, ch * scale, out)
    print(run / "crop.png")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
