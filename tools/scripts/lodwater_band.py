"""LOD-SEAM-WATER metric: the colour across the seam of a lake. Pure Python on the pictures of `lod_look_shots.py` (T truth, L test, M mask = L with MC_LOD_DEBUG=10).

Per image column the seam is the row where the distant-terrain water mask (class 2) ends and the real terrain begins (the real side is nearer = lower on screen). The
band is the rows from -HALF to +HALF px round that row; the numbers are the mean CIELAB dE76 of L against T over the band's water pixels (columns whose seam row has
water above and below), the same for T2 against T (the noise floor: animated water), and the profile per row offset. Lower is better; the step the user sees is the
jump of the profile at offset 0.

    python -I tools/scripts/lodwater_band.py --t T.png --l L.png --m M.png [--t2 T2.png] [--half 12] [--label before]
    python -I tools/scripts/lodwater_band.py selftest
"""
import argparse
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import lod_look_metrics as lm  # noqa: E402

NONE = lm.NONE


def seam_rows(codes, w, h, run=6):
    """{column: row} of the last distant-water pixel above real terrain: `run` mask pixels of class 2 above (incl. the row) and `run` NONE pixels below it."""
    out = {}
    for x in range(w):
        for y in range(run, h - run - 1):
            if codes[y][x] != NONE and codes[y][x] // 4 == 2 and codes[y + 1][x] == NONE:
                if all(codes[y - k][x] != NONE and codes[y - k][x] // 4 == 2 for k in range(run)) and all(codes[y + 1 + k][x] == NONE for k in range(run)):
                    out[x] = y
                    break
    return out


def bluish(p):
    return p[2] > p[0] + 8


def band(T, L, codes, half=12, rows=None):
    """(mean dE over the band, profile {offset: mean dE}, columns used)."""
    rows = rows or seam_rows(codes, L.w, L.h)
    prof = {o: [0.0, 0] for o in range(-half, half + 1)}
    cols = 0
    for x, yb in rows.items():
        if yb - half < 0 or yb + half >= L.h:
            continue
        if not (bluish(L.px(x, yb - 2)) and bluish(L.px(x, yb + 3)) and bluish(T.px(x, yb + 3))):
            continue
        cols += 1
        for o in range(-half, half + 1):
            d = lm.delta_e(L.px(x, yb + o), T.px(x, yb + o))
            prof[o][0] += d
            prof[o][1] += 1
    mean = {o: (s / n if n else None) for o, (s, n) in prof.items()}
    vals = [v for v in mean.values() if v is not None]
    return (sum(vals) / len(vals) if vals else None), mean, cols


def report(label, T, L, M, T2=None, half=12):
    codes = lm.decode_mask(M)
    rows = seam_rows(codes, L.w, L.h)
    m, prof, cols = band(T, L, codes, half, rows)
    lines = [f"[{label}] seam band +-{half} px: columns {cols}, mean dE(L, T) " + (f"{m:.2f}" if m is not None else "-")]
    if T2 is not None:
        m2, _, _ = band(T, T2, codes, half, rows)
        lines.append(f"[{label}] noise floor dE(T2, T) over the same rows: " + (f"{m2:.2f}" if m2 is not None else "-"))
    lines.append(f"[{label}] profile (offset px: dE; negative = distant side): " + " ".join(f"{o}:{v:.1f}" for o, v in prof.items() if v is not None))
    return "\n".join(lines), m


def selftest():
    w, h = 40, 60
    codes = [bytes([8 if y < 30 else NONE] * w) for y in range(h)]  # class 2 band 0 above row 30
    rows = seam_rows(codes, w, h)
    assert rows == {x: 29 for x in range(w)}, rows
    blue = bytes([40, 60, 200] * (w * h))
    T = lm.Img(w, h, blue)
    L = lm.Img(w, h, blue)
    m, prof, cols = band(T, L, codes, 6)
    assert m == 0.0 and cols == w, (m, cols)
    # a darker real side: rows below 30 differ
    dark = bytearray(blue)
    for y in range(30, h):
        for x in range(w):
            o = (y * w + x) * 3
            dark[o:o + 3] = bytes([20, 40, 150])
    Ld = lm.Img(w, h, bytes(dark))
    m2, prof2, _ = band(T, Ld, codes, 6)
    assert m2 > 3 and prof2[-3] == 0.0 and prof2[3] > 5, (m2, prof2)
    print("lodwater_band selftest OK")
    return 0


def main():
    if len(sys.argv) > 1 and sys.argv[1] == "selftest":
        return selftest()
    ap = argparse.ArgumentParser()
    ap.add_argument("--t", required=True)
    ap.add_argument("--l", required=True)
    ap.add_argument("--m", required=True)
    ap.add_argument("--t2", default="")
    ap.add_argument("--half", type=int, default=12)
    ap.add_argument("--label", default="")
    a = ap.parse_args()
    text, _ = report(a.label or Path(a.l).stem, lm.Img.load(a.t), lm.Img.load(a.l), lm.Img.load(a.m), lm.Img.load(a.t2) if a.t2 else None, a.half)
    print(text)
    return 0


if __name__ == "__main__":
    sys.exit(main())
