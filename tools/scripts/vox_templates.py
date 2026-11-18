#!/usr/bin/env python3
"""Draws the villager look TEMPLATES (VOX A5-8): UV-map guides of the three layers the game loads from your own folder.

    python -I tools/scripts/vox_templates.py [--out DIR] [--no-base]

Writes, into .gib/Textures/Villagers/templates/ (or --out):
    hat_template.png    face_template.png    badge_template.png        64 x 64: the regions of the layer, outlined in colour (paint over them)
    hat_template_x8.png face_template_x8.png badge_template_x8.png     the same at 8x, with labels, a pixel grid and a legend

The layers are boxes drawn over the villager model, textured from a 64 x 64 file each (docs/extensions/villagers/TEXTURES.md):
    hat_<profession>.png   the head box inflated 0.5, read at 32,0   (the hat; one file per profession, plus hat_consul.png)
    face_<name>.png        the head (0,0) and the nose (24,0), inflated 0.02, alpha-blended over the villager (the face pool)
    badge_<level>.png      the robe box inflated 0.55, read at 0,38  (the level badge; badge_1.png .. badge_5.png)
Only the texels inside the outlined regions are ever drawn; transparent texels show the villager. The guides sit over a faint copy of the
villager's own texture (farmer.png of the 1.6.4 jar) when the jar is there, so you can see what the layer covers. Pure Python, no packages.
Never commit the pictures (.gib/ is ignored); the script is the committed part.
"""
import argparse
import struct
import sys
import zlib
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
DEFAULT_OUT = ROOT / ".gib" / "Textures" / "Villagers" / "templates"
JAR = ROOT / "vendor-private" / "1.6.4" / "client.jar"
BASE_ENTRIES = ("assets/minecraft/textures/entity/villager/farmer.png", "textures/entity/villager/farmer.png")
SIZE = 64
SCALE = 8

# ---- the box layouts of the 1.6.4 villager model (ModelBox UV unwrap) ---------------------------------------------------------------

FACE_NAMES = ("TOP", "BOTTOM", "RIGHT", "FRONT", "LEFT", "BACK")
COLOURS = {  # opaque outline colours (r, g, b)
    "TOP": (255, 220, 0),
    "BOTTOM": (255, 140, 0),
    "RIGHT": (235, 50, 50),
    "FRONT": (40, 220, 70),
    "LEFT": (60, 130, 255),
    "BACK": (190, 70, 230),
}


def cube_regions(u, v, w, h, d):
    """The six faces of a box with texture offset (u, v), size w x h x d: name -> (x, y, width, height) in texels."""
    return {
        "TOP": (u + d, v, w, d),
        "BOTTOM": (u + d + w, v, w, d),
        "RIGHT": (u, v + d, d, h),
        "FRONT": (u + d, v + d, w, h),
        "LEFT": (u + d + w, v + d, d, h),
        "BACK": (u + 2 * d + w, v + d, w, h),
    }


HEAD = (0, 0, 8, 10, 8)       # the villager's head, texture offset 0,0
NOSE = (24, 0, 2, 4, 2)       # the nose
HAT = (32, 0, 8, 10, 8)       # the hat box (the head box inflated 0.5): offset 32,0
ROBE = (0, 38, 8, 18, 6)      # the robe box: offset 0,38 (the badge is drawn on its inflated copy)
CHEST = (1, 1, 6, 5)          # the suggested badge spot inside the robe's FRONT face (x, y offset from the face's corner, size)

# name, [(box, label prefix or None, emphasised face)], note lines
LAYERS = {
    "hat": {
        "file": "HAT_<PROFESSION>.PNG",
        "boxes": [(HAT, "", "FRONT")],
        "ghost": [(HEAD, "")],
        "notes": ["ONE FILE PER PROFESSION", "HAT_FARMER HAT_CONSUL ...", "THE BOX IS THE HEAD + 0.5", "FRONT = WHAT YOU SEE FACING", "THE VILLAGER", "GREY = THE PLAIN HEAD"],
    },
    "face": {
        "file": "FACE_<NAME>.PNG",
        "boxes": [(HEAD, "HEAD ", "FRONT"), (NOSE, "", None)],
        "ghost": [],
        "notes": ["ANY NUMBER OF FILES", "FACE_1 FACE_2 FACE_SCAR ...", "EACH VILLAGER GETS ONE", "FRONT = THE FACE", "NOSE AT 24,0", "ALPHA BLENDS OVER THE SKIN"],
    },
    "badge": {
        "file": "BADGE_<LEVEL>.PNG",
        "boxes": [(ROBE, "ROBE ", "FRONT")],
        "ghost": [],
        "notes": ["BADGE_1 .. BADGE_5", "DRAWN OVER THE ROBE", "DASHES = A BADGE SPOT", "ON THE CHEST", "THE ROBE FRONT IS", "WHAT YOU SEE"],
    },
}

# ---- a 3 x 5 pixel font (upper case, digits and a few signs) -----------------------------------------------------------------------

def _glyph(ch):
    rows = {
        "A": [".#.", "#.#", "###", "#.#", "#.#"], "B": ["##.", "#.#", "##.", "#.#", "##."], "C": [".##", "#..", "#..", "#..", ".##"],
        "D": ["##.", "#.#", "#.#", "#.#", "##."], "E": ["###", "#..", "##.", "#..", "###"], "F": ["###", "#..", "##.", "#..", "#.."],
        "G": [".##", "#..", "#.#", "#.#", ".##"], "H": ["#.#", "#.#", "###", "#.#", "#.#"], "I": ["###", ".#.", ".#.", ".#.", "###"],
        "J": ["..#", "..#", "..#", "#.#", ".#."], "K": ["#.#", "#.#", "##.", "#.#", "#.#"], "L": ["#..", "#..", "#..", "#..", "###"],
        "M": ["#.#", "###", "###", "#.#", "#.#"], "N": ["##.", "#.#", "#.#", "#.#", "#.#"], "O": [".#.", "#.#", "#.#", "#.#", ".#."],
        "P": ["##.", "#.#", "##.", "#..", "#.."], "Q": [".#.", "#.#", "#.#", "##.", ".##"], "R": ["##.", "#.#", "##.", "#.#", "#.#"],
        "S": [".##", "#..", ".#.", "..#", "##."], "T": ["###", ".#.", ".#.", ".#.", ".#."], "U": ["#.#", "#.#", "#.#", "#.#", "###"],
        "V": ["#.#", "#.#", "#.#", "#.#", ".#."], "W": ["#.#", "#.#", "###", "###", "#.#"], "X": ["#.#", "#.#", ".#.", "#.#", "#.#"],
        "Y": ["#.#", "#.#", ".#.", ".#.", ".#."], "Z": ["###", "..#", ".#.", "#..", "###"],
        "0": ["###", "#.#", "#.#", "#.#", "###"], "1": [".#.", "##.", ".#.", ".#.", "###"], "2": ["##.", "..#", ".#.", "#..", "###"],
        "3": ["##.", "..#", ".#.", "..#", "##."], "4": ["#.#", "#.#", "###", "..#", "..#"], "5": ["###", "#..", "##.", "..#", "##."],
        "6": [".##", "#..", "###", "#.#", "###"], "7": ["###", "..#", ".#.", ".#.", ".#."], "8": ["###", "#.#", "###", "#.#", "###"],
        "9": ["###", "#.#", "###", "..#", "##."],
        ".": ["...", "...", "...", "...", ".#."], "_": ["...", "...", "...", "...", "###"], "-": ["...", "...", "###", "...", "..."],
        ":": ["...", ".#.", "...", ".#.", "..."], "/": ["..#", "..#", ".#.", "#..", "#.."], "<": ["..#", ".#.", "#..", ".#.", "..#"],
        ">": ["#..", ".#.", "..#", ".#.", "#.."], "=": ["...", "###", "...", "###", "..."], ",": ["...", "...", "...", ".#.", "#.."],
        " ": ["...", "...", "...", "...", "..."],
    }
    return rows.get(ch.upper(), rows[" "])


# ---- a tiny PNG codec (RGBA out; 8-bit non-interlaced in) -------------------------------------------------------------------------


def encode_png(width, height, rgba):
    """`rgba`: width * height * 4 bytes."""
    raw = b"".join(b"\x00" + bytes(rgba[y * width * 4:(y + 1) * width * 4]) for y in range(height))

    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")


def decode_png(data):
    """(width, height, rgba bytes) of an 8-bit non-interlaced PNG (grey, grey+alpha, RGB, RGBA or palette); ValueError otherwise."""
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError("not a PNG")
    pos, ihdr, idat, plte, trns = 8, None, b"", b"", b""
    while pos + 8 <= len(data):
        n, tag = struct.unpack(">I4s", data[pos:pos + 8])
        body = data[pos + 8:pos + 8 + n]
        pos += 12 + n
        if tag == b"IHDR":
            ihdr = struct.unpack(">IIBBBBB", body)
        elif tag == b"IDAT":
            idat += body
        elif tag == b"PLTE":
            plte = body
        elif tag == b"tRNS":
            trns = body
    if ihdr is None:
        raise ValueError("no IHDR")
    w, h, depth, ctype, _, _, interlace = ihdr
    channels = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}.get(ctype)
    if depth != 8 or interlace or channels is None:
        raise ValueError("unsupported PNG (need 8-bit, not interlaced)")
    raw = zlib.decompress(idat)
    stride = w * channels
    rows, prev = [], bytearray(stride)
    for y in range(h):
        f = raw[y * (stride + 1)]
        line = bytearray(raw[y * (stride + 1) + 1:(y + 1) * (stride + 1)])
        for i in range(stride):
            a = line[i - channels] if i >= channels else 0
            b = prev[i]
            c = prev[i - channels] if i >= channels else 0
            if f == 1:
                line[i] = (line[i] + a) & 255
            elif f == 2:
                line[i] = (line[i] + b) & 255
            elif f == 3:
                line[i] = (line[i] + ((a + b) >> 1)) & 255
            elif f == 4:
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                line[i] = (line[i] + (a if pa <= pb and pa <= pc else b if pb <= pc else c)) & 255
            elif f != 0:
                raise ValueError("bad filter")
        rows.append(line)
        prev = line
    out = bytearray()
    for line in rows:
        for x in range(w):
            px = line[x * channels:(x + 1) * channels]
            if ctype == 6:
                out += px
            elif ctype == 2:
                out += bytes(px) + b"\xff"
            elif ctype == 0:
                out += bytes([px[0]] * 3) + b"\xff"
            elif ctype == 4:
                out += bytes([px[0]] * 3) + bytes([px[1]])
            else:
                i = px[0]
                out += plte[i * 3:i * 3 + 3] + bytes([trns[i] if i < len(trns) else 255])
    return w, h, bytes(out)


# ---- drawing -----------------------------------------------------------------------------------------------------------------------


class Canvas:
    def __init__(self, w, h):
        self.w, self.h = w, h
        self.px = bytearray(w * h * 4)

    def put(self, x, y, c, a=255):
        """Source-over of colour c (r, g, b) at alpha a onto the pixel."""
        if not (0 <= x < self.w and 0 <= y < self.h):
            return
        i = (y * self.w + x) * 4
        da = self.px[i + 3]
        oa = a + da * (255 - a) // 255
        if oa == 0:
            return
        for k in range(3):
            self.px[i + k] = (c[k] * a + self.px[i + k] * da * (255 - a) // 255) // oa
        self.px[i + 3] = oa

    def rect(self, x, y, w, h, c, a=255):
        for yy in range(y, y + h):
            for xx in range(x, x + w):
                self.put(xx, yy, c, a)

    def outline(self, x, y, w, h, c, a=255, dashed=False):
        for xx in range(x, x + w):
            for yy in (y, y + h - 1):
                if not dashed or (xx + yy) % 2 == 0:
                    self.put(xx, yy, c, a)
        for yy in range(y, y + h):
            for xx in (x, x + w - 1):
                if not dashed or (xx + yy) % 2 == 0:
                    self.put(xx, yy, c, a)

    def text(self, x, y, s, c, scale=1, a=255):
        for ch in s:
            for ry, row in enumerate(_glyph(ch)):
                for rx, bit in enumerate(row):
                    if bit == "#":
                        self.rect(x + rx * scale, y + ry * scale, scale, scale, c, a)
            x += 4 * scale

    def png(self):
        return encode_png(self.w, self.h, self.px)


def load_base(jar=JAR):
    """The villager's plain texture (64 x 64 RGBA bytes) from the 1.6.4 jar, or None."""
    try:
        with zipfile.ZipFile(jar) as z:
            for name in BASE_ENTRIES:
                if name in z.namelist():
                    w, h, rgba = decode_png(z.read(name))
                    return rgba if (w, h) == (SIZE, SIZE) else None
    except (OSError, ValueError, zipfile.BadZipFile, zlib.error, struct.error):
        pass
    return None


def regions_of(layer):
    """[(face name, (x, y, w, h), emphasised, label prefix)] of every box of a layer, and the ghost (reference) boxes."""
    spec = LAYERS[layer]
    out = []
    for box, prefix, emph in spec["boxes"]:
        for name, r in cube_regions(*box).items():
            out.append((name, r, name == emph, prefix))
    ghosts = [r for box, _ in spec["ghost"] for r in cube_regions(*box).values()]
    return out, ghosts


def draw_small(layer, base, letters=True):
    """The 64 x 64 guide: faint base, tinted regions, 1 texel outlines, a one-letter label where it fits."""
    c = Canvas(SIZE, SIZE)
    if base:
        for y in range(SIZE):
            for x in range(SIZE):
                i = (y * SIZE + x) * 4
                if base[i + 3] > 0:
                    c.put(x, y, tuple(base[i:i + 3]), 70)
    regions, ghosts = regions_of(layer)
    for (x, y, w, h) in ghosts:
        c.outline(x, y, w, h, (150, 150, 150), 160)
    for name, (x, y, w, h), emph, _ in regions:
        col = COLOURS[name]
        c.rect(x, y, w, h, col, 70 if emph else 35)
        c.outline(x, y, w, h, col, 255)
        if letters and w >= 4 and h >= 6:
            c.text(x + (w - 3) // 2, y + (h - 5) // 2, name[0], col, 1, 255)
    if layer == "badge":
        fx, fy, fw, fh = cube_regions(*ROBE)["FRONT"]
        c.outline(fx + CHEST[0], fy + CHEST[1], CHEST[2], CHEST[3], (255, 255, 255), 255, dashed=True)
    return c


def draw_big(layer, small):
    """The 8x guide: the small one scaled up, a pixel grid, full labels in the regions, the legend underneath."""
    big = Canvas(SIZE * SCALE, SIZE * SCALE)
    for y in range(SIZE * SCALE):
        for x in range(SIZE * SCALE):
            i = ((y // SCALE) * SIZE + x // SCALE) * 4
            if small.px[i + 3]:
                big.put(x, y, tuple(small.px[i:i + 3]), small.px[i + 3])
    for k in range(SIZE + 1):
        big.rect(k * SCALE, 0, 1, SIZE * SCALE, (128, 128, 128), 50 if k % 8 else 120)
        big.rect(0, k * SCALE, SIZE * SCALE, 1, (128, 128, 128), 50 if k % 8 else 120)
    regions, _ = regions_of(layer)
    for name, (x, y, w, h), _, prefix in regions:
        word = name if w * SCALE >= len(name) * 8 else name[0]
        if prefix and w * SCALE >= len(prefix + name) * 8:
            word = prefix + name
        px, py = x * SCALE + (w * SCALE - len(word) * 8 + 2) // 2, y * SCALE + (h * SCALE - 10) // 2
        big.text(px + 1, py + 1, word, (0, 0, 0), 2, 200)
        big.text(px, py, word, COLOURS[name], 2)
    # the legend: free space of the sheet, below the used rows
    spec = LAYERS[layer]
    ly, lx = (30 * SCALE, 30 * SCALE) if layer == "badge" else (22 * SCALE, 2 * SCALE)
    lines = [spec["file"], "64 X 64 PNG, TRANSPARENT = NOTHING"] + spec["notes"]
    big.rect(lx - 6, ly - 6, max(len(t) for t in lines) * 8 + 10, len(lines) * 14 + 8, (0, 0, 0), 215)
    for n, line in enumerate(lines):
        big.text(lx, ly + n * 14, line, (255, 255, 255) if n == 0 else (210, 210, 210), 2)
    return big


def make(out, base=None):
    """Writes the six pictures into `out`; returns their paths."""
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)
    paths = []
    for layer in LAYERS:
        small = draw_small(layer, base)
        big = draw_big(layer, draw_small(layer, base, letters=False))
        for name, cv in ((f"{layer}_template.png", small), (f"{layer}_template_x8.png", big)):
            (out / name).write_bytes(cv.png())
            paths.append(out / name)
    return paths


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--out", default=str(DEFAULT_OUT), help=f"the folder to write (default {DEFAULT_OUT})")
    ap.add_argument("--no-base", action="store_true", help="skip the faint copy of the villager texture")
    a = ap.parse_args(argv)
    base = None if a.no_base else load_base()
    paths = make(a.out, base)
    for p in paths:
        print(p)
    if not a.no_base and base is None:
        print("(no villager texture found in vendor-private/1.6.4/client.jar: guides drawn without the faint base)", file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
