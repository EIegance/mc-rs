#!/usr/bin/env python3
"""
make_studio_icon.py - the World Studio's icon: the old isometric crafting table (the classic 3D item icon), drawn from the
user's OWN textures (crafting_table_top / _front / _side in the 1.6.4 client.jar). Never committed: the PNG goes to
.gib/icons/mc-rs.worldstudio.icon.png, the icon directory build-support/icon.rs reads (the main checkout's for a worktree).

Pure Python (zlib + struct, like gen_ctm_testpack.py; Pillow is not in the isolated interpreter): a PNG decoder for the 8-bit
RGB / RGBA files of the jar, nearest-neighbour sampling, 256 x 256 RGBA with a transparent background. Shading as the vanilla
item render: top 100 %, front (left face) 80 %, side (right face) 60 %.

Usage: python -I tools/scripts/make_studio_icon.py [--jar PATH] [--out PATH]
package_personal.py calls ensure() before the cross build when the icon is missing: a missing jar or texture is a warning, never an error.
"""
import argparse
import math
import struct
import sys
import zipfile
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(Path(__file__).resolve().parent))
import worktree  # noqa: E402

NAME = "mc-rs.worldstudio.icon.png"
SIZE = 256
MARGIN = 8
JAR = ROOT / "vendor-private" / "1.6.4" / "client.jar"
TEXTURES = {"top": "crafting_table_top", "front": "crafting_table_front", "side": "crafting_table_side"}
SHADE = {"top": 1.0, "front": 0.8, "side": 0.6}
# the visible faces of the unit cube: origin O, texture u-axis A (columns, left to right), v-axis B (rows, top to bottom)
FACES = {
    "top": ((0, 1, 0), (1, 0, 0), (0, 0, 1)),
    "front": ((0, 1, 1), (1, 0, 0), (0, -1, 0)),
    "side": ((1, 1, 1), (0, 0, -1), (0, -1, 0)),
}
LOAD_ERRORS = (OSError, KeyError, ValueError, zipfile.BadZipFile)


def png_decode(data):
    """(width, height, RGBA bytes) of an 8-bit, non-interlaced RGB or RGBA PNG; ValueError for anything else."""
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError("not a PNG")
    pos, w, h, ctype, idat = 8, 0, 0, None, []
    while pos + 8 <= len(data):
        n, kind = struct.unpack(">I4s", data[pos:pos + 8])
        body = data[pos + 8:pos + 8 + n]
        pos += 12 + n
        if kind == b"IHDR":
            w, h, depth, ctype, _comp, _filt, interlace = struct.unpack(">IIBBBBB", body)
            if depth != 8 or ctype not in (2, 6) or interlace:
                raise ValueError(f"unsupported PNG (bit depth {depth}, colour type {ctype}, interlace {interlace})")
        elif kind == b"IDAT":
            idat.append(body)
        elif kind == b"IEND":
            break
    if not w or not h or ctype is None:
        raise ValueError("PNG without IHDR")
    bpp = 4 if ctype == 6 else 3
    raw = unfilter(zlib.decompress(b"".join(idat)), w, h, bpp)
    if bpp == 4:
        return w, h, bytes(raw)
    rgba = bytearray(w * h * 4)
    rgba[0::4], rgba[1::4], rgba[2::4] = raw[0::3], raw[1::3], raw[2::3]
    rgba[3::4] = b"\xff" * (w * h)
    return w, h, bytes(rgba)


def unfilter(raw, w, h, bpp):
    """The scanlines of a PNG with their filter bytes undone (types 0-4, PNG spec 9.2)."""
    stride = w * bpp
    if len(raw) < h * (stride + 1):
        raise ValueError("PNG data too short")
    out = bytearray(h * stride)
    prev = bytearray(stride)
    pos = 0
    for y in range(h):
        f = raw[pos]
        line = bytearray(raw[pos + 1:pos + 1 + stride])
        pos += stride + 1
        for i in range(stride):
            a = line[i - bpp] if i >= bpp else 0
            b = prev[i]
            if f == 0:
                continue
            if f == 1:
                pred = a
            elif f == 2:
                pred = b
            elif f == 3:
                pred = (a + b) >> 1
            elif f == 4:
                c = prev[i - bpp] if i >= bpp else 0
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                pred = a if pa <= pb and pa <= pc else (b if pb <= pc else c)
            else:
                raise ValueError(f"PNG filter type {f}")
            line[i] = (line[i] + pred) & 255
        out[y * stride:(y + 1) * stride] = line
        prev = line
    return out


def png_encode(w, h, rgba):
    """An 8-bit RGBA PNG (filter 0 on every row)."""
    stride = w * 4
    raw = b"".join(b"\x00" + bytes(rgba[y * stride:(y + 1) * stride]) for y in range(h))

    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body) & 0xFFFFFFFF)

    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b""))


def project(x, y, z):
    """Isometric (30 degrees): screen x = (x - z) cos 30, screen y = (x + z) / 2 - y (y grows downwards, as in the image)."""
    return ((x - z) * math.cos(math.radians(30)), (x + z) * 0.5 - y)


def render(faces):
    """faces: {"top"|"front"|"side": (w, h, RGBA bytes)} -> SIZE x SIZE RGBA bytes, transparent outside the cube."""
    # the cube spans screen y from -1 to 1 (two units tall): that fills the icon minus the margin
    scale = (SIZE - 2 * MARGIN) / 2.0
    half = SIZE / 2.0
    geo = {}
    for name, (o, a, b) in FACES.items():
        # project() is linear: the screen vectors of the face's axes are the projections of A and B themselves
        po, (a0, a1), (b0, b1) = project(*o), project(*a), project(*b)
        geo[name] = (po, (a0, a1), (b0, b1), a0 * b1 - b0 * a1)
    out = bytearray(SIZE * SIZE * 4)
    for py in range(SIZE):
        sy = (py + 0.5 - half) / scale
        for px in range(SIZE):
            sx = (px + 0.5 - half) / scale
            for name in ("top", "front", "side"):
                (ox, oy), (a0, a1), (b0, b1), det = geo[name]
                dx, dy = sx - ox, sy - oy
                u = (dx * b1 - b0 * dy) / det
                v = (a0 * dy - a1 * dx) / det
                if 0.0 <= u < 1.0 and 0.0 <= v < 1.0:
                    tw, th, tex = faces[name]
                    tx, ty = min(tw - 1, int(u * tw)), min(th - 1, int(v * th))
                    src = (ty * tw + tx) * 4
                    k = SHADE[name]
                    dst = (py * SIZE + px) * 4
                    out[dst] = int(tex[src] * k)
                    out[dst + 1] = int(tex[src + 1] * k)
                    out[dst + 2] = int(tex[src + 2] * k)
                    out[dst + 3] = tex[src + 3]
                    break
    return bytes(out)


def load_faces(jar):
    """The three crafting-table textures of the client jar (assets/minecraft/textures/blocks/<name>.png)."""
    with zipfile.ZipFile(jar) as z:
        return {face: png_decode(z.read(f"assets/minecraft/textures/blocks/{tex}.png")) for face, tex in TEXTURES.items()}


def make(jar, out):
    """Writes the icon to out (its folder is created); returns out. Raises LOAD_ERRORS when the jar or a texture is missing."""
    rgba = render(load_faces(jar))
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_bytes(png_encode(SIZE, SIZE, rgba))
    return out


def default_out():
    """The icon directory like build-support/icon.rs and cross_build.icon_dir: <repo>/.gib/icons when it exists, else the main checkout's."""
    for d in (ROOT / ".gib" / "icons", worktree.main_root() / ".gib" / "icons"):
        if d.is_dir():
            return d / NAME
    return worktree.main_root() / ".gib" / "icons" / NAME


def ensure(jar=JAR, out=None):
    """package_personal's step: the icon when it is missing. Returns its path, or None with a warning (the World Studio then
    builds without its icon). Never raises: the package is not failed for an icon."""
    out = out or default_out()
    if out.is_file():
        return out
    try:
        return make(jar, out)
    except Exception as e:  # noqa: BLE001 - a packaging step must not fail on the icon
        print(f"[studio-icon] WARNING: {out.name} not made ({e}); the World Studio builds without its icon", file=sys.stderr)
        return None


def main(argv):
    ap = argparse.ArgumentParser(description="The World Studio icon from the user's crafting-table textures.")
    ap.add_argument("--jar", type=Path, default=JAR, help="the 1.6.4 client jar (default: vendor-private/1.6.4/client.jar)")
    ap.add_argument("--out", type=Path, default=None, help="the PNG (default: the icon directory's mc-rs.worldstudio.icon.png)")
    a = ap.parse_args(argv)
    out = a.out or default_out()
    try:
        path = make(a.jar, out)
    except LOAD_ERRORS as e:
        print(f"[studio-icon] no icon: {e}", file=sys.stderr)
        return 1
    print(f"[studio-icon] {path}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
