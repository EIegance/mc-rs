"""The metrics of the LOD look rig (LOD-LOOK LK-0, docs/extensions/lod/LOOK-PLAN.md section 4). Pure Python (no numpy / Pillow): 8-bit RGB images as
(w, h, bytes) from screendiff.read_png.

Inputs per scene, all the same camera: T = the truth (real chunks to the render distance), L = the test (the ring on, distant terrain from N chunks), M = the
mask picture (L rendered with `MC_LOD_DEBUG=10`: a distant-terrain pixel is (255, 20 * (class * 4 + band), 255); class 0 terrain, 1 foliage, 2 water; band 0 = under
128 blocks, 1 = 128-256, 2 = 256-512, 3 = beyond), and T2 = a rerun of T (the noise floor: leaf flicker, animated water).

Per band and class (blocks of 8 x 8 pixels that are at least 75 % one code):
  dE      mean CIELAB (dE76) of the block means, L against T            colour, brightness, biome tint
  std     mean 8 x 8 luminance standard deviation, L / T                 texture detail (target 0.8 - 1.25)
  ssim    SSIM of 8 x 8 windows of the half-size luminance               structure, shading
Per scene: sky   the share of foliage pixels that look like sky, L and T (cut-outs; within +-25 % of T)
           seam  mean |dY| across the ring line / beside it, L and T     (the step at the real <-> LOD border)
           streak connected 1-3 px dark runs in the water mask, L and T  (the dark lines on far water)
           temporal  mean |d| between neighbouring frames of a pan in the distant-terrain pixels
A metric passes at <= 1.5 x its noise floor (T against T2).

LOD-V2 V2-0 adds the seam-fault metrics (docs/extensions/lod/V2-PLAN.md section 3) and the refine clock:
           blue    thin light-blue runs on the water side of a water / terrain border (`blue_outline`: the pale outline round shallows, fault 2)
           gaps    = `streak_terrain`: dark 1-3 px lines on terrain (fault 3: the slits at sand terraces); water streaks = fault 1
           level step  mean |dY| across the edges between two drawn levels (`level_step`, from the debug-view-1 picture) / beside them (the tier steps, L6): LEGACY, ~95 % of it
                       is top-vs-side face shading inside one level; `level_step2` classifies by hue, counts top|top pairs only, skips the fog (needs the debug-6 picture)
           ttd     seconds from joining until the drawn detail stops changing (`ttd_from_log`, the `[lod-ttd]` lines of MC_LOD_LOG)
"""
import math
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import screendiff  # noqa: E402

CLASSES = ["terrain", "foliage", "water"]
BANDS = ["64-128", "128-256", "256-512"]
NONE = 255
BS = 8


class Img:
    def __init__(self, w, h, rgb):
        self.w, self.h, self.rgb = w, h, rgb
        self._y = None

    @staticmethod
    def load(path):
        return Img(*screendiff.read_png(path))

    def y_rows(self):
        """Luminance (0..255, integer Rec. 709 weights) as one bytes row a line."""
        if self._y is None:
            w, rgb = self.w, self.rgb
            rows = []
            for y in range(self.h):
                row = rgb[y * w * 3:(y + 1) * w * 3]
                rows.append(bytes((54 * r + 183 * g + 19 * b) >> 8 for r, g, b in zip(row[0::3], row[1::3], row[2::3])))
            self._y = rows
        return self._y

    def px(self, x, y):
        o = (y * self.w + x) * 3
        return self.rgb[o], self.rgb[o + 1], self.rgb[o + 2]


def decode_mask(m):
    """The code of every pixel of a mask picture: class * 4 + band, or NONE. Returns one bytes row a line."""
    out = []
    w = m.w
    for y in range(m.h):
        row = m.rgb[y * w * 3:(y + 1) * w * 3]
        rs, gs, bs = row[0::3], row[1::3], row[2::3]
        line = bytearray(b"\xff" * w)
        for x in range(w):
            if rs[x] > 249 and bs[x] > 249:
                g = gs[x]
                k = (g + 10) // 20
                if k <= 11 and abs(g - 20 * k) <= 6:
                    line[x] = k
        out.append(bytes(line))
    return out


def block_codes(codes, w, h, bs=BS, frac=0.75):
    """Per block the code that at least `frac` of its pixels have, else NONE. Returns a list of rows of codes (h // bs rows of w // bs)."""
    out = []
    need = int(bs * bs * frac)
    for by in range(h // bs):
        row = []
        rows = codes[by * bs:(by + 1) * bs]
        for bx in range(w // bs):
            cnt = {}
            for r in rows:
                for c in r[bx * bs:(bx + 1) * bs]:
                    cnt[c] = cnt.get(c, 0) + 1
            code = max(cnt, key=cnt.get)
            row.append(code if cnt[code] >= need and code != NONE else NONE)
        out.append(row)
    return out


def block_stats(img, bs=BS):
    """Per block: ((mean r, g, b), luminance std). Rows of blocks."""
    w, h = img.w, img.h
    yr = img.y_rows()
    out = []
    n = bs * bs
    for by in range(h // bs):
        row = []
        ys = yr[by * bs:(by + 1) * bs]
        rgbrows = [img.rgb[(by * bs + k) * w * 3:(by * bs + k + 1) * w * 3] for k in range(bs)]
        for bx in range(w // bs):
            s = s2 = 0
            sr = sg = sb = 0
            for k in range(bs):
                seg = ys[k][bx * bs:(bx + 1) * bs]
                s += sum(seg)
                s2 += sum(v * v for v in seg)
                px = rgbrows[k][bx * bs * 3:(bx + 1) * bs * 3]
                sr += sum(px[0::3])
                sg += sum(px[1::3])
                sb += sum(px[2::3])
            mean = s / n
            row.append(((sr / n, sg / n, sb / n), math.sqrt(max(0.0, s2 / n - mean * mean))))
        out.append(row)
    return out


def srgb_to_lab(r, g, b):
    def lin(c):
        c /= 255.0
        return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4

    rl, gl, bl = lin(r), lin(g), lin(b)
    x = (0.4124 * rl + 0.3576 * gl + 0.1805 * bl) / 0.95047
    y = 0.2126 * rl + 0.7152 * gl + 0.0722 * bl
    z = (0.0193 * rl + 0.1192 * gl + 0.9505 * bl) / 1.08883

    def f(t):
        return t ** (1 / 3) if t > 0.008856 else 7.787 * t + 16 / 116

    fx, fy, fz = f(x), f(y), f(z)
    return 116 * fy - 16, 500 * (fx - fy), 200 * (fy - fz)


def delta_e(a, b):
    la, lb = srgb_to_lab(*a), srgb_to_lab(*b)
    return math.sqrt(sum((p - q) ** 2 for p, q in zip(la, lb)))


def half_y(img):
    """The luminance at half size (2 x 2 mean), rows of bytes."""
    yr = img.y_rows()
    out = []
    for y in range(img.h // 2):
        a, b = yr[2 * y], yr[2 * y + 1]
        out.append(bytes((a[2 * x] + a[2 * x + 1] + b[2 * x] + b[2 * x + 1]) >> 2 for x in range(img.w // 2)))
    return out


def ssim_window(a, b):
    n = len(a)
    ma, mb = sum(a) / n, sum(b) / n
    va = sum((v - ma) ** 2 for v in a) / n
    vb = sum((v - mb) ** 2 for v in b) / n
    cov = sum((p - ma) * (q - mb) for p, q in zip(a, b)) / n
    c1, c2 = (0.01 * 255) ** 2, (0.03 * 255) ** 2
    return ((2 * ma * mb + c1) * (2 * cov + c2)) / ((ma * ma + mb * mb + c1) * (va + vb + c2))


def ssim_blocks(ha, hb, codes_blocks, w, h):
    """SSIM per 8 x 8 window of the half-size luminance; the window covers a 16 x 16 pixel block (whose 8 x 8 block codes must agree). Returns {code: [ssim]}."""
    out = {}
    for by in range(0, len(codes_blocks) - 1, 2):
        for bx in range(0, len(codes_blocks[0]) - 1, 2):
            c = codes_blocks[by][bx]
            if c == NONE or not (codes_blocks[by][bx + 1] == codes_blocks[by + 1][bx] == codes_blocks[by + 1][bx + 1] == c):
                continue
            a = b = None
            a = [v for k in range(8) for v in ha[by * 4 + k][bx * 4:bx * 4 + 8]]
            b = [v for k in range(8) for v in hb[by * 4 + k][bx * 4:bx * 4 + 8]]
            out.setdefault(c, []).append(ssim_window(a, b))
    return out


def sky_like(r, g, b):
    return b > r + 30 and b > g + 10 and b > 140


def sky_fraction(img, codes, cls=1):
    n = hit = 0
    for y in range(img.h):
        row = img.rgb[y * img.w * 3:(y + 1) * img.w * 3]
        cr = codes[y]
        for x in range(img.w):
            c = cr[x]
            if c != NONE and c // 4 == cls:
                n += 1
                if sky_like(row[3 * x], row[3 * x + 1], row[3 * x + 2]):
                    hit += 1
    return (hit / n) if n else 0.0, n


def seam_step(img, codes):
    """(mean |dY| across the border, mean |dY| beside it) at the places where a distant-terrain pixel is directly above a pixel that is neither distant terrain nor sky-like:
    the real <-> distant border of the ring. (None, None, 0) when there is none."""
    yr = img.y_rows()
    across = beside = 0.0
    n = 0
    for y in range(8, img.h - 8):
        up, dn = codes[y - 1], codes[y]
        for x in range(img.w):
            if up[x] != NONE and dn[x] == NONE and codes[y + 3][x] == NONE and codes[y - 4][x] != NONE:
                r, g, b = img.px(x, y)
                if sky_like(r, g, b):
                    continue
                across += abs(yr[y + 1][x] - yr[y - 2][x])
                beside += (abs(yr[y + 6][x] - yr[y + 3][x]) + abs(yr[y - 4][x] - yr[y - 7][x])) / 2 if y + 6 < img.h and y - 7 >= 0 else 0
                n += 1
    return (across / n, beside / n, n) if n else (None, None, 0)


def streaks(img, codes, min_len=6, ratio=0.8, cls=2, min_ref=30):
    """Dark 1-3 px runs in the water mask: a water pixel clearly darker than both water pixels 4 px away on opposite sides (vertically or horizontally).
    Returns (number of connected runs of at least `min_len` pixels, pixels flagged, water pixels)."""
    yr = img.y_rows()
    w, h = img.w, img.h
    water = [[c != NONE and c // 4 == cls for c in row] for row in codes]
    flagged = set()
    total = 0
    for y in range(4, h - 4):
        for x in range(4, w - 4):
            if not water[y][x]:
                continue
            total += 1
            v = yr[y][x]
            if water[y - 4][x] and water[y + 4][x]:
                ref = min(yr[y - 4][x], yr[y + 4][x])
                if ref >= min_ref and v < ratio * ref:
                    flagged.add((x, y))
                    continue
            if water[y][x - 4] and water[y][x + 4]:
                ref = min(yr[y][x - 4], yr[y][x + 4])
                if ref >= min_ref and v < ratio * ref:
                    flagged.add((x, y))
    return _count_runs(flagged, min_len) + (len(flagged), total)


def _count_runs(flagged, min_len):
    """The number of 8-connected groups of at least `min_len` flagged pixels (a 1-tuple, so callers can extend it)."""
    seen = set()
    runs = 0
    for p in flagged:
        if p in seen:
            continue
        stack, size = [p], 0
        seen.add(p)
        while stack:
            cx, cy = stack.pop()
            size += 1
            for dx in (-1, 0, 1):
                for dy in (-1, 0, 1):
                    q = (cx + dx, cy + dy)
                    if q in flagged and q not in seen:
                        seen.add(q)
                        stack.append(q)
        if size >= min_len:
            runs += 1
    return (runs,)


def blue_outline(img, codes, min_len=6, ref_dist=6, gain=1.25, min_ref=30):
    """FAULT 2: a pale blue run on the water side of a water / terrain border: a water-mask pixel that is blue (b >= r + 20), within 3 px of a terrain-mask
    pixel on one side and clearly lighter (x `gain`) than the water `ref_dist` px away on the other side. Returns (runs, pixels flagged, water pixels), like `streaks`."""
    yr = img.y_rows()
    w, h = img.w, img.h
    m = 3 + ref_dist
    flagged = set()
    total = 0
    for y in range(m, h - m):
        crow = codes[y]
        for x in range(m, w - m):
            c = crow[x]
            if c == NONE or c // 4 != 2:
                continue
            total += 1
            r, g, b = img.px(x, y)
            if b < r + 20:
                continue
            v = yr[y][x]
            for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1)):
                if not any(codes[y + dy * d][x + dx * d] != NONE and codes[y + dy * d][x + dx * d] // 4 == 0 for d in (1, 2, 3)):
                    continue
                oc = codes[y - dy * ref_dist][x - dx * ref_dist]
                if oc == NONE or oc // 4 != 2:
                    continue
                ref = yr[y - dy * ref_dist][x - dx * ref_dist]
                if ref >= min_ref and v > gain * ref:
                    flagged.add((x, y))
                    break
    return _count_runs(flagged, min_len) + (len(flagged), total)


def level_step(L, D1, codes, thresh=24):
    """The tier step (L6): mean |dY| of L across the edges between two drawn levels, and beside them. `D1` is the same picture with `MC_LOD_DEBUG=1` (a colour
    a level), `codes` the distant-terrain mask. Returns (across, beside, edge pixels); (None, None, 0) without an edge."""
    yr = L.y_rows()
    w, h = L.w, L.h
    across = beside = 0.0
    n = 0
    for y in range(8, h - 8):
        for x in range(8, w - 8):
            if codes[y][x] == NONE:
                continue
            a = D1.px(x, y)
            for dx, dy in ((1, 0), (0, 1)):
                if codes[y + dy][x + dx] == NONE:
                    continue
                b = D1.px(x + dx, y + dy)
                if max(abs(a[0] - b[0]), abs(a[1] - b[1]), abs(a[2] - b[2])) <= thresh:
                    continue
                across += abs(yr[y + 2 * dy][x + 2 * dx] - yr[y - dy][x - dx])
                beside += (abs(yr[y - dy][x - dx] - yr[y - 4 * dy][x - 4 * dx]) + abs(yr[y + 5 * dy][x + 5 * dx] - yr[y + 2 * dy][x + 2 * dx])) / 2
                n += 1
    return (across / n, beside / n, n) if n else (None, None, 0)


# the debug-1 colours of lod.wgsl `level_color` and the face shades of `shade_of` (top, sides 0.8 / 0.6, bottom)
LEVEL_COLORS = [(0.2, 0.8, 0.2), (0.9, 0.9, 0.1), (1.0, 0.5, 0.1), (0.9, 0.1, 0.1), (0.8, 0.2, 0.8), (0.2, 0.4, 1.0), (0.1, 0.9, 0.9), (1.0, 1.0, 1.0)]
FACE_SHADES = (1.0, 0.8, 0.6, 0.5)
_CLASS_CACHE = {}


def classify_level(rgb, tol=10):
    """(level, shade index) of a debug-1 pixel, or None: the nearest `level colour x face shade` (the debug view multiplies the level colour by the face shade, so
    the HUE names the level and the brightness ratio the face: shade index 0 = a top face). A pixel further than `tol` per channel from every pair (an anti-aliased
    edge, sky, a real chunk) is None."""
    if rgb in _CLASS_CACHE:
        return _CLASS_CACHE[rgb]
    best, best_err = None, tol + 1
    for lv, c in enumerate(LEVEL_COLORS):
        for si, sh in enumerate(FACE_SHADES):
            err = max(abs(rgb[k] - c[k] * sh * 255.0) for k in range(3))
            if err < best_err:
                best, best_err = (lv, si), err
    _CLASS_CACHE[rgb] = best
    return best


def level_step2(L, D1, codes, D6=None, fog_start=None, tol=10, fog_level=None, only_class=None):
    """The level-border step, fixed (LOD-BORDER-METRIC; the old `level_step` counted face folds inside one level: the debug-1 colour is level x face shade).
    A border is a pair of neighbouring pixels of two different levels that are BOTH top faces (shade 1.0), the sample either side of it is that level's top too, all six
    samples (x-4d .. x+5d) lie in the distant-terrain mask and, when `D6` (the debug-6 distance picture) and `fog_start` (blocks) are given, none of the four nearest is in
    the fog ramp (distance >= fog_start; the debug-6 picture saturates at 1023 blocks, so `fog_level` also skips every pair whose coarse level is >= it: the levels that start
    beyond the fog start). Per pair of levels (fine, coarse): n, mean |dY| across / beside, the signed mean (coarse - fine) dY across it.
    Returns {'pairs': {(fine, coarse): (n, across, beside, signed)}, 'n', 'across', 'beside', 'signed', 'fogged' (candidate pairs skipped for fog)};
    across / beside / signed None without a border. `only_class` (mask class: 0 terrain, 1 foliage, 2 water) keeps only the borders whose two pixels and two samples are of that class
    (the leaf lead: foliage brightness across the level where the leaves turn opaque)."""
    yr = L.y_rows()
    w, h = L.w, L.h
    cls = []
    rgb = D1.rgb
    for y in range(h):
        row = rgb[y * w * 3:(y + 1) * w * 3]
        crow = codes[y]
        cls.append([classify_level((row[3 * x], row[3 * x + 1], row[3 * x + 2])) if crow[x] != NONE and (only_class is None or crow[x] // 4 == only_class) else None for x in range(w)])
    dist = None
    if D6 is not None and fog_start is not None:
        d6 = D6.rgb

        def dist(x, y):
            o = (y * w + x) * 3
            return ((d6[o] << 8) | d6[o + 1]) / 64.0
    acc = {}
    fogged = 0
    for y in range(8, h - 8):
        for x in range(8, w - 8):
            a = cls[y][x]
            if a is None or a[1] != 0:
                continue
            for dx, dy in ((1, 0), (0, 1)):
                b = cls[y + dy][x + dx]
                if b is None or b[1] != 0 or b[0] == a[0]:
                    continue
                s_in, s_out = cls[y - dy][x - dx], cls[y + 2 * dy][x + 2 * dx]
                if s_in is None or s_in != a or s_out is None or s_out != b:
                    continue
                if any(codes[y + k * dy][x + k * dx] == NONE for k in (-4, 5)):
                    continue
                if (fog_level is not None and max(a[0], b[0]) >= fog_level) or (dist is not None and max(dist(x + k * dx, y + k * dy) for k in (-1, 0, 1, 2)) >= fog_start):
                    fogged += 1
                    continue
                fine_is_a = a[0] < b[0]
                yin, yout = yr[y - dy][x - dx], yr[y + 2 * dy][x + 2 * dx]
                y_fine, y_coarse = (yin, yout) if fine_is_a else (yout, yin)
                across = abs(yout - yin)
                beside = (abs(yin - yr[y - 4 * dy][x - 4 * dx]) + abs(yr[y + 5 * dy][x + 5 * dx] - yout)) / 2
                r = acc.setdefault((min(a[0], b[0]), max(a[0], b[0])), [0, 0.0, 0.0, 0.0])
                r[0] += 1
                r[1] += across
                r[2] += beside
                r[3] += y_coarse - y_fine
    pairs = {k: (v[0], v[1] / v[0], v[2] / v[0], v[3] / v[0]) for k, v in sorted(acc.items())}
    n = sum(v[0] for v in pairs.values())
    if not n:
        return {"pairs": pairs, "n": 0, "across": None, "beside": None, "signed": None, "fogged": fogged}
    return {"pairs": pairs, "n": n, "across": sum(v[0] * v[1] for v in pairs.values()) / n, "beside": sum(v[0] * v[2] for v in pairs.values()) / n,
            "signed": sum(v[0] * v[3] for v in pairs.values()) / n, "fogged": fogged}


def format_step2(r):
    """The report lines of a `level_step2` result (one overall, one per level pair)."""
    if not r["n"]:
        return ["no unfogged top-to-top level border in this picture" + (f" ({r['fogged']} candidate pairs in the fog)" if r["fogged"] else "")]
    out = [f"top|top level borders (unfogged): {r['n']} pairs, |dY| across / beside {r['across']:.2f} / {r['beside']:.2f}: excess {r['across'] - r['beside']:+.2f}, signed (coarse - fine) {r['signed']:+.2f} ({r['fogged']} more skipped in the fog)"]
    for (f, c), (n, a, b, sg) in r["pairs"].items():
        out.append(f"    L{f}|L{c}: {n} pairs, across / beside {a:.2f} / {b:.2f}: excess {a - b:+.2f}, signed {sg:+.2f}")
    return out


def class_band_means(L, codes, cls=1):
    """The leaf probe (LOD-BORDER-METRIC): per distance band (0 = under 128 blocks .. 3 = beyond 512) the mean luminance and the pixel count of the distant-terrain pixels of
    class `cls` (1 = foliage) in `L`, by `codes` (the mask of the SAME picture). Returns {band: (mean Y, pixels)}."""
    yr = L.y_rows()
    acc = {}
    for y in range(L.h):
        row, crow = yr[y], codes[y]
        for x in range(L.w):
            c = crow[x]
            if c != NONE and c // 4 == cls:
                a = acc.setdefault(c % 4, [0, 0])
                a[0] += row[x]
                a[1] += 1
    return {b: (v[0] / v[1], v[1]) for b, v in sorted(acc.items())}


def ttd_from_log(text, settle=3, hz=20.0):
    """The time-until-sharp from the `[lod-ttd] age A bt B wanted W waiting N queued Q resident R uploads U` lines of a run with MC_LOD_LOG (one a second):
    the age (seconds after joining) of the first line from which the plan has nothing left to wait for (waiting 0, queued 0, nodes wanted) and the upload
    counter stays equal for `settle` lines. Returns {'sharp_s', 'samples', 'last_age_s', 'last_waiting'}; sharp_s None when it never settled."""
    rows = []
    for line in text.splitlines():
        if not line.startswith("[lod-ttd] "):
            continue
        f = line.split()
        try:
            kv = {f[i]: int(f[i + 1]) for i in range(1, len(f) - 1, 2)}
        except ValueError:
            continue
        if all(k in kv for k in ("age", "wanted", "waiting", "queued", "uploads")):
            rows.append(kv)
    out = {"sharp_s": None, "sharp_view_s": None, "samples": len(rows), "last_age_s": rows[-1]["age"] / hz if rows else None, "last_waiting": rows[-1]["waiting"] if rows else None}
    for i in range(len(rows) - settle + 1):
        win = rows[i:i + settle]
        if all(r["wanted"] > 0 and r["waiting"] == 0 and r["queued"] == 0 for r in win) and len({r["uploads"] for r in win}) == 1:
            out["sharp_s"] = rows[i]["age"] / hz
            break
    # V2-2: the time until what the horizon field says is in view (or about to be) is sharp: the nodes it calls hidden may still wait (lines without the field: absent)
    for i in range(len(rows) - settle + 1):
        win = rows[i:i + settle]
        if all("view_waiting" in r and r["wanted"] > 0 and r["view_waiting"] == 0 for r in win) and len({r["uploads"] for r in win}) == 1:
            out["sharp_view_s"] = rows[i]["age"] / hz
            break
    return out


def temporal(frames, codes):
    """Mean |dY| between neighbouring frames over the distant-terrain pixels (codes of the first frame's mask), per pair."""
    out = []
    ys = [f.y_rows() for f in frames]
    for a, b in zip(ys, ys[1:]):
        s = n = 0
        for y in range(len(a)):
            cr = codes[y]
            for x in range(len(a[y])):
                if cr[x] != NONE:
                    s += abs(a[y][x] - b[y][x])
                    n += 1
        out.append(s / n if n else 0.0)
    return out


def measure(T, L, M, T2=None, codes=None):
    """All metrics of one scene. Returns a dict: 'cells' {(class, band): {...}}, 'sky', 'seam', 'streak'."""
    codes = codes or decode_mask(M)
    bc = block_codes(codes, T.w, T.h)
    st, sl = block_stats(T), block_stats(L)
    s2 = block_stats(T2) if T2 is not None else None
    ha, hb = half_y(T), half_y(L)
    ss = ssim_blocks(ha, hb, bc, T.w, T.h)
    cells = {}
    for cls in range(3):
        for band in range(3):
            code = cls * 4 + band
            idx = [(by, bx) for by, row in enumerate(bc) for bx, c in enumerate(row) if c == code]
            if not idx:
                continue
            de = [delta_e(st[by][bx][0], sl[by][bx][0]) for by, bx in idx]
            sd_t = sum(st[by][bx][1] for by, bx in idx) / len(idx)
            sd_l = sum(sl[by][bx][1] for by, bx in idx) / len(idx)
            cell = {"blocks": len(idx), "dE": sum(de) / len(de), "std_ratio": (sd_l / sd_t) if sd_t > 1e-6 else float("nan"), "ssim": (sum(ss.get(code, [])) / len(ss[code])) if ss.get(code) else float("nan")}
            if s2 is not None:
                cell["dE_floor"] = sum(delta_e(st[by][bx][0], s2[by][bx][0]) for by, bx in idx) / len(idx)
                sd2 = sum(s2[by][bx][1] for by, bx in idx) / len(idx)
                cell["std_floor"] = (sd2 / sd_t) if sd_t > 1e-6 else float("nan")
            cells[(cls, band)] = cell
    out = {"cells": cells}
    out["sky"] = {"L": sky_fraction(L, codes)[0], "T": sky_fraction(T, codes)[0], "pixels": sky_fraction(T, codes)[1]}
    out["seam"] = {"L": seam_step(L, codes), "T": seam_step(T, codes)}
    out["streak"] = {"L": streaks(L, codes), "T": streaks(T, codes)}
    out["blue"] = {"L": blue_outline(L, codes), "T": blue_outline(T, codes)}
    # (the black lines of the first baseline were on sand and grass step faces, not on water: the same test over the terrain class, black = under half of both neighbours)
    out["streak_terrain"] = {"L": streaks(L, codes, ratio=0.4, cls=0, min_ref=60), "T": streaks(T, codes, ratio=0.4, cls=0, min_ref=60)}
    if T2 is not None:
        out["blue"]["T2"] = blue_outline(T2, codes)
        out["streak"]["T2"] = streaks(T2, codes)
        out["streak_terrain"]["T2"] = streaks(T2, codes, ratio=0.4, cls=0, min_ref=60)
    return out


def format_scene(name, r):
    lines = [f"[{name}]"]
    for (cls, band), c in sorted(r["cells"].items()):
        f = f"  {CLASSES[cls]:8s} {BANDS[band]:8s} blocks {c['blocks']:6d}  dE {c['dE']:6.2f}"
        if "dE_floor" in c:
            f += f" (floor {c['dE_floor']:5.2f})"
        f += f"  std L/T {c['std_ratio']:5.2f}"
        if "std_floor" in c:
            f += f" (T2/T {c['std_floor']:4.2f})"
        f += f"  ssim {c['ssim']:5.3f}"
        lines.append(f)
    s = r["sky"]
    lines.append(f"  canopy sky fraction: L {s['L']:.3f}  T {s['T']:.3f}  ({s['pixels']} foliage pixels)")
    a, b = r["seam"]["L"], r["seam"]["T"]
    if a[0] is not None and b[0] is not None:
        lines.append(f"  seam step |dY| across / beside: L {a[0]:.2f} / {a[1]:.2f}  T {b[0]:.2f} / {b[1]:.2f}  ({a[2]} border pixels): excess {a[0] - b[0]:+.2f}")
    else:
        lines.append("  seam step: no border in this picture")
    st = r["streak"]
    lines.append(f"  water streaks: L {st['L'][0]} runs ({st['L'][1]} px of {st['L'][2]})  T {st['T'][0]} runs ({st['T'][1]} px)" + (f"  T2 {st['T2'][0]} runs" if "T2" in st else ""))
    bl = r["blue"]
    lines.append(f"  pale-blue outline runs (shore): L {bl['L'][0]} runs ({bl['L'][1]} px)  T {bl['T'][0]} runs ({bl['T'][1]} px)" + (f"  T2 {bl['T2'][0]} runs" if "T2" in bl else ""))
    st = r["streak_terrain"]
    lines.append(f"  dark lines on terrain: L {st['L'][0]} runs ({st['L'][1]} px of {st['L'][2]})  T {st['T'][0]} runs ({st['T'][1]} px)" + (f"  T2 {st['T2'][0]} runs" if "T2" in st else ""))
    return "\n".join(lines)


def heat(a, b, gain=8):
    """|A - B| x gain as red over a dimmed grey copy of A."""
    out = bytearray(a.w * a.h * 3)
    A, B = a.rgb, b.rgb
    for i in range(0, len(A), 3):
        d = max(abs(A[i] - B[i]), abs(A[i + 1] - B[i + 1]), abs(A[i + 2] - B[i + 2]))
        g = (A[i] + A[i + 1] + A[i + 2]) // 12
        out[i], out[i + 1], out[i + 2] = (max(g, min(255, d * gain)), g, g) if d else (g, g, g)
    return Img(a.w, a.h, bytes(out))


def half(img):
    w, h = img.w // 2, img.h // 2
    out = bytearray(w * h * 3)
    for y in range(h):
        a = img.rgb[2 * y * img.w * 3:(2 * y + 1) * img.w * 3]
        b = img.rgb[(2 * y + 1) * img.w * 3:(2 * y + 2) * img.w * 3]
        o = y * w * 3
        for c in range(3):
            ac, bc_ = a[c::3], b[c::3]
            out[o + c:o + w * 3:3] = bytes((ac[2 * x] + ac[2 * x + 1] + bc_[2 * x] + bc_[2 * x + 1]) >> 2 for x in range(w))
    return Img(w, h, bytes(out))


def hstack(imgs):
    h = imgs[0].h
    rows = bytearray()
    for y in range(h):
        for im in imgs:
            rows += im.rgb[y * im.w * 3:(y + 1) * im.w * 3]
    return Img(sum(i.w for i in imgs), h, bytes(rows))


# ---------------------------------------------------------------- self test on synthetic images
def _solid(w, h, c):
    return Img(w, h, bytes(c) * (w * h))


def _mask(w, h, code, region=None):
    """A mask picture with `code` in the region (x0, y0, x1, y1) (default all) and black elsewhere."""
    px = bytearray(w * h * 3)
    x0, y0, x1, y1 = region or (0, 0, w, h)
    for y in range(y0, y1):
        for x in range(x0, x1):
            o = (y * w + x) * 3
            px[o], px[o + 1], px[o + 2] = 255, 20 * code, 255
    return Img(w, h, bytes(px))


def selftest():
    w, h = 64, 64
    codes = decode_mask(_mask(w, h, 0))
    assert all(c == 0 for row in codes for c in row), "the terrain band 0 code decodes"
    assert decode_mask(_mask(w, h, 9))[0][0] == 9, "water band 1"
    assert all(c == NONE for row in decode_mask(_solid(w, h, (120, 170, 255))) for c in row), "sky is not a code"
    # identical images: dE 0, std 1, ssim 1
    import random

    rnd = random.Random(7)
    noisy = Img(w, h, bytes(rnd.randrange(60, 200) for _ in range(w * h * 3)))
    r = measure(noisy, noisy, _mask(w, h, 0), T2=noisy)
    c = r["cells"][(0, 0)]
    assert c["dE"] < 1e-9 and abs(c["std_ratio"] - 1) < 1e-9 and c["ssim"] > 0.999 and c["dE_floor"] < 1e-9, c
    # a flat image against a noisy one: the texture detail is lost
    flat = _solid(w, h, (130, 130, 130))
    c = measure(noisy, flat, _mask(w, h, 0))["cells"][(0, 0)]
    assert c["std_ratio"] < 0.05 and c["ssim"] < 0.5, c
    # a colour shift is a dE
    c = measure(_solid(w, h, (100, 150, 60)), _solid(w, h, (60, 150, 100)), _mask(w, h, 0))["cells"][(0, 0)]
    assert c["dE"] > 20, c
    assert delta_e((10, 20, 30), (10, 20, 30)) == 0 and 0 < delta_e((0, 0, 0), (255, 255, 255)) <= 101
    # a dark 2 px line across a water mask is one streak; a clean water picture has none
    water = _mask(w, h, 8)
    clean = _solid(w, h, (40, 80, 120))
    assert streaks(clean, decode_mask(water))[0] == 0
    px = bytearray(clean.rgb)
    for y in (30, 31):
        for x in range(8, 56):
            o = (y * w + x) * 3
            px[o:o + 3] = bytes((10, 20, 30))
    assert streaks(Img(w, h, bytes(px)), decode_mask(water))[0] == 1, "one run"
    # a 20 px wide dark band is a shape, not a streak
    px = bytearray(clean.rgb)
    for y in range(20, 40):
        for x in range(8, 56):
            o = (y * w + x) * 3
            px[o:o + 3] = bytes((10, 20, 30))
    assert streaks(Img(w, h, bytes(px)), decode_mask(water))[0] == 0
    # FAULT 2 metric: a 2 px pale-blue strip on the water side of a water / terrain border is one outline run; plain water against sand has none
    bw, bh = 96, 64
    bmask = bytearray(bw * bh * 3)
    for y in range(bh):
        for x in range(bw):
            code = 8 if x < 48 else 0  # water on the left, terrain on the right
            o = (y * bw + x) * 3
            bmask[o], bmask[o + 1], bmask[o + 2] = 255, 20 * code, 255
    bcodes = decode_mask(Img(bw, bh, bytes(bmask)))
    shore = bytearray(bw * bh * 3)
    for y in range(bh):
        for x in range(bw):
            o = (y * bw + x) * 3
            shore[o:o + 3] = bytes((40, 80, 120)) if x < 48 else bytes((200, 180, 130))
    assert blue_outline(Img(bw, bh, bytes(shore)), bcodes)[0] == 0, "plain shore: no outline"
    lit = bytearray(shore)
    for y in range(bh):
        for x in (46, 47):
            o = (y * bw + x) * 3
            lit[o:o + 3] = bytes((110, 170, 230))
    assert blue_outline(Img(bw, bh, bytes(lit)), bcodes)[0] == 1, "a pale-blue strip along the border: one run"
    # FAULT 3 / 1 metrics are `streaks` over the terrain / water classes: a black 2 px line across terrain is one dark line
    terr = _solid(w, h, (170, 150, 100))
    px = bytearray(terr.rgb)
    for y in (30, 31):
        for x in range(8, 56):
            o = (y * w + x) * 3
            px[o:o + 3] = bytes((5, 5, 5))
    assert streaks(Img(w, h, bytes(px)), decode_mask(_mask(w, h, 0)), ratio=0.4, cls=0, min_ref=60)[0] == 1, "a dark gap on terrain"
    assert streaks(terr, decode_mask(_mask(w, h, 0)), ratio=0.4, cls=0, min_ref=60)[0] == 0
    # level step: a brightness jump of 50 at the edge of two level colours against none
    d1 = bytearray(w * h * 3)
    jump = bytearray(w * h * 3)
    for y in range(h):
        for x in range(w):
            o = (y * w + x) * 3
            d1[o:o + 3] = bytes((200, 40, 40)) if x < 32 else bytes((40, 40, 200))
            jump[o:o + 3] = bytes((90, 90, 90)) if x < 32 else bytes((140, 140, 140))
    cds = decode_mask(_mask(w, h, 0))
    across, beside, n = level_step(Img(w, h, bytes(jump)), Img(w, h, bytes(d1)), cds)
    assert n == h - 16 and across > 40 and beside < 1, (across, beside, n)
    assert level_step(_solid(w, h, (90, 90, 90)), Img(w, h, bytes(d1)), cds)[0] == 0
    assert level_step(Img(w, h, bytes(jump)), _solid(w, h, (200, 40, 40)), cds)[2] == 0, "no level edge, no step"
    # level step 2 (LOD-BORDER-METRIC): synthetic debug-1 pictures. Left half level 0, right half level 1; a top|top border with a luminance jump of 30 is a step, face folds
    # inside ONE level (top 1.0 against side 0.8: the old metric's 95 %) and a top|side level pair are not; a fogged border is skipped.
    def lvl_px(lv, sh):
        return tuple(int(round(c * sh * 255)) for c in LEVEL_COLORS[lv])

    assert classify_level(lvl_px(0, 1.0)) == (0, 0) and classify_level(lvl_px(1, 0.8)) == (1, 1) and classify_level(lvl_px(3, 0.6)) == (3, 2)
    assert classify_level((120, 130, 140)) is None, "not a level colour"
    sw, sh_ = 64, 40
    scd = decode_mask(_mask(sw, sh_, 0))

    def pic(fn):
        b = bytearray(sw * sh_ * 3)
        for y in range(sh_):
            for x in range(sw):
                o = (y * sw + x) * 3
                b[o:o + 3] = bytes(fn(x, y))
        return Img(sw, sh_, bytes(b))

    lum_jump = pic(lambda x, y: (100,) * 3 if x < 32 else (130,) * 3)
    both_top = pic(lambda x, y: lvl_px(0, 1.0) if x < 32 else lvl_px(1, 1.0))
    r = level_step2(lum_jump, both_top, scd)
    assert r["n"] == sh_ - 16 and r["pairs"][(0, 1)][0] == r["n"] and abs(r["across"] - 30) < 1e-9 and r["beside"] == 0 and r["signed"] == 30, r
    # swapped sides: the coarse level on the left, the signed step is still coarse - fine (here the coarse side is the darker one)
    r = level_step2(lum_jump, pic(lambda x, y: lvl_px(1, 1.0) if x < 32 else lvl_px(0, 1.0)), scd)
    assert r["signed"] == -30 and r["pairs"][(0, 1)][0] == r["n"], r
    # face folds inside one level (a terrace riser: top | side of level 0, luminance jump 40) make no step at all
    fold_l, fold_d1 = pic(lambda x, y: (100,) * 3 if x < 32 else (60,) * 3), pic(lambda x, y: lvl_px(0, 1.0) if x < 32 else lvl_px(0, 0.8))
    assert level_step2(fold_l, fold_d1, scd)["n"] == 0
    # a top | side pair of two DIFFERENT levels is a silhouette, not a top|top border
    assert level_step2(lum_jump, pic(lambda x, y: lvl_px(0, 1.0) if x < 32 else lvl_px(1, 0.8)), scd)["n"] == 0
    # the old metric calls the same fold an edge (its 95 %)
    assert level_step(fold_l, fold_d1, scd)[2] > 0
    # fog: debug-6 distance (blocks x 64 in R / G); the border at 500 blocks counts with fog from 672, not with fog from 400
    d6 = pic(lambda x, y: ((500 * 64) >> 8, (500 * 64) & 255, 0))
    assert level_step2(lum_jump, both_top, scd, d6, 672.0)["n"] == sh_ - 16
    rf = level_step2(lum_jump, both_top, scd, d6, 400.0)
    assert rf["n"] == 0 and rf["across"] is None and rf["fogged"] == sh_ - 16, rf
    # a border with an anti-aliased (unclassifiable) sample beside it is dropped
    assert level_step2(lum_jump, pic(lambda x, y: lvl_px(0, 1.0) if x < 31 else ((120, 130, 140) if x == 31 else lvl_px(1, 1.0))), scd)["n"] == 0
    # fog_level: the coarse level 1 is in the fog from level 1 on: skipped
    assert level_step2(lum_jump, both_top, scd, fog_level=1)["n"] == 0 and level_step2(lum_jump, both_top, scd, fog_level=2)["n"] == sh_ - 16
    # only_class: the same border in a terrain mask is no foliage border, in a foliage mask it is one
    assert level_step2(lum_jump, both_top, scd, only_class=1)["n"] == 0 and level_step2(lum_jump, both_top, decode_mask(_mask(sw, sh_, 4)), only_class=1)["n"] == sh_ - 16
    assert format_step2(level_step2(lum_jump, both_top, scd))[1].startswith("    L0|L1:")
    # class_band_means: foliage of band 1 is 100, of band 2 is 140; terrain is ignored
    cb_codes = decode_mask(_mask(sw, sh_, 5, (0, 0, 32, sh_)))  # class 1, band 1 on the left half
    assert class_band_means(lum_jump, cb_codes) == {1: (100.0, 32 * sh_)}, class_band_means(lum_jump, cb_codes)
    assert class_band_means(lum_jump, decode_mask(_mask(sw, sh_, 0))) == {}
    # the refine clock: waiting nodes fall to 0, the uploads stop at 40 from age 200 on
    log = "noise\n" + "".join(f"[lod-ttd] age {a} bt 0 wanted 50 waiting {max(0, 9 - a // 40)} queued {max(0, 5 - a // 60)} resident 40 uploads {min(a, 200) // 5}\n" for a in range(0, 401, 20))
    t = ttd_from_log(log)
    assert t["samples"] == 21 and t["sharp_s"] == 18.0, t  # waiting 0 from age 360 (a / 40 = 9), queued 0 from 300; three equal rows 360, 380, 400
    assert ttd_from_log("[lod-ttd] age 20 bt 0 wanted 50 waiting 4 queued 0 resident 1 uploads 3\n" * 5)["sharp_s"] is None, "never settled"
    # V2-2: what the horizon calls hidden may still wait: the view clock stops earlier than the full one
    log = "".join(f"[lod-ttd] age {a} bt 0 wanted 50 waiting {max(0, 9 - a // 40)} queued 3 resident 40 uploads {min(a, 120) // 5} view_waiting {max(0, 3 - a // 40)} hidden 6\n" for a in range(0, 401, 20))
    t = ttd_from_log(log)
    assert t["sharp_view_s"] == 6.0 and t["sharp_s"] is None, t
    assert ttd_from_log("nothing")["sharp_s"] is None and ttd_from_log("")["samples"] == 0
    # canopy sky: foliage pixels that are sky coloured
    foliage = _mask(w, h, 4)
    sky = _solid(w, h, (120, 170, 255))
    assert sky_fraction(sky, decode_mask(foliage))[0] == 1.0 and sky_fraction(_solid(w, h, (40, 120, 30)), decode_mask(foliage))[0] == 0.0
    # seam step: distant terrain (code) above real (no code), a brightness jump of 60 across the line against no jump
    top_mask = _mask(w, h, 0, (0, 0, w, 32))
    a = bytearray(w * h * 3)
    for y in range(h):
        v = 100 if y < 32 else 160
        a[y * w * 3:(y + 1) * w * 3] = bytes((v, v - 20, v - 40)) * w
    across, beside, n = seam_step(Img(w, h, bytes(a)), decode_mask(top_mask))
    assert n == w and across > 50 and beside < 1, (across, beside, n)
    across, beside, n = seam_step(_solid(w, h, (100, 80, 60)), decode_mask(top_mask))
    assert across == 0 and n == w
    # temporal: identical frames 0, a shifted noise 'frame' > 0
    t = temporal([noisy, noisy, flat], decode_mask(_mask(w, h, 0)))
    assert t[0] == 0 and t[1] > 10, t
    # the report prints
    text = format_scene("self", measure(noisy, flat, _mask(w, h, 0), T2=noisy))
    assert "terrain" in text and "water streaks" in text
    print("lod_look_metrics selftest OK")


if __name__ == "__main__":
    if len(sys.argv) > 1 and sys.argv[1] == "selftest":
        selftest()
    else:
        print(__doc__)
