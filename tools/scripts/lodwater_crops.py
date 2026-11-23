"""LOD-SEAM-WATER: the shots for the report. From the rig's pictures (lod_look_shots.py, one root per water colour: `<root>/<build>/<scene>-L.png`, `<root>/truth/<scene>-rd32-w2000-T.png`)
writes full copies (before / after / truth) and one strip per scene: the rows round the seam, 2x, stacked before / after / truth.

    python -I tools/scripts/lodwater_crops.py --out U:/mcwt/reports/lod-seam-water-shots --root vanilla=D:/.../lwv32 --root tint=D:/.../lwt32 [--before b0 --after b1]
"""
import argparse
import shutil
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import lod_look_metrics as lm  # noqa: E402
import lodwater_band as lb  # noqa: E402
import screendiff  # noqa: E402


def crop(img, x0, y0, x1, y1, k=2):
    rows = []
    for y in range(y0, y1):
        r = img.rgb[(y * img.w + x0) * 3:(y * img.w + x1) * 3]
        line = b"".join(r[i:i + 3] * k for i in range(0, len(r), 3))
        rows.extend([line] * k)
    return (x1 - x0) * k, (y1 - y0) * k, b"".join(rows)


def seam_box(codes, w, h, pad_y=22, width=640):
    rows = lb.seam_rows(codes, w, h)
    if not rows:
        return None
    xs = sorted(rows)
    cx = xs[len(xs) // 2]
    x0 = max(0, min(w - width, cx - width // 2))
    ys = [rows[x] for x in xs if x0 <= x < x0 + width] or list(rows.values())
    y0 = max(0, min(ys) - pad_y)
    y1 = min(h, max(ys) + pad_y)
    return x0, y0, x0 + width, max(y1, y0 + 2 * pad_y)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True)
    ap.add_argument("--root", action="append", required=True, help="name=dir")
    ap.add_argument("--before", default="b0")
    ap.add_argument("--after", default="b1")
    ap.add_argument("--scenes", default="HO,OS")
    a = ap.parse_args()
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    for spec in a.root:
        name, d = spec.split("=", 1)
        d = Path(d)
        for scene in a.scenes.split(","):
            files = {"before": d / a.before / f"{scene}-L.png", "after": d / a.after / f"{scene}-L.png", "truth": d / "truth" / f"{scene}-rd32-w2000-T.png"}
            if not all(f.exists() for f in files.values()):
                print("missing", name, scene)
                continue
            for k, f in files.items():
                shutil.copyfile(f, out / f"{name}-{scene}-{k}.png")
            m = lm.Img.load(d / a.before / f"{scene}-M@10.png")
            box = seam_box(lm.decode_mask(m), m.w, m.h)
            if not box:
                print("no seam in", name, scene)
                continue
            parts = [crop(lm.Img.load(files[k]), *box) for k in ("before", "after", "truth")]
            w = parts[0][0]
            gap = b"\x00\x00\x00" * w * 4
            rgb = parts[0][2] + gap + parts[1][2] + gap + parts[2][2]
            h = sum(p[1] for p in parts) + 8
            screendiff.write_png(str(out / f"{name}-{scene}-strip.png"), w, h, rgb)
            print("strip", name, scene, box)
    return 0


if __name__ == "__main__":
    sys.exit(main())
