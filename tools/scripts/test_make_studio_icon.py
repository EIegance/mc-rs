"""Unit tests of make_studio_icon.py: three synthetic 16 x 16 textures in a temp dir (no Mojang file), a fake client jar.
Run: python -I tools/scripts/test_make_studio_icon.py"""
import struct
import sys
import tempfile
import unittest
import zipfile
import zlib
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import make_studio_icon as msi  # noqa: E402

TOP, FRONT, SIDE = (200, 40, 40), (40, 200, 40), (40, 40, 200)


def paeth(a, b, c):
    p = a + b - c
    pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
    return a if pa <= pb and pa <= pc else (b if pb <= pc else c)


def filtered_png(w, h, rgba):
    """An RGBA PNG whose rows use filters 0..4 in turn (the jar's textures do too), so the decoder's unfilter is tested."""
    stride = w * 4
    raw = bytearray()
    prev = bytes(stride)
    for y in range(h):
        line = rgba[y * stride:(y + 1) * stride]
        f = y % 5
        raw.append(f)
        for i in range(stride):
            x = line[i]
            a = line[i - 4] if i >= 4 else 0
            b = prev[i]
            c = prev[i - 4] if i >= 4 else 0
            pred = (0, a, b, (a + b) // 2, paeth(a, b, c))[f]
            raw.append((x - pred) & 255)
        prev = line

    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body) & 0xFFFFFFFF)

    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(bytes(raw))) + chunk(b"IEND", b""))


def solid(w, colour):
    return bytes(colour + (255,)) * (w * w)


def fake_jar(path, textures):
    with zipfile.ZipFile(path, "w") as z:
        for name, data in textures.items():
            z.writestr(f"assets/minecraft/textures/blocks/{name}.png", data)
    return path


class MakeStudioIconTest(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="studio-icon-"))
        self.textures = {
            "crafting_table_top": filtered_png(16, 16, solid(16, TOP)),
            "crafting_table_front": filtered_png(16, 16, solid(16, FRONT)),
            "crafting_table_side": filtered_png(16, 16, solid(16, SIDE)),
        }
        self.jar = fake_jar(self.tmp / "client.jar", self.textures)

    def tearDown(self):
        for p in sorted(self.tmp.rglob("*"), reverse=True):
            p.unlink() if p.is_file() else p.rmdir()
        self.tmp.rmdir()

    def pixel(self, rgba, x, y):
        i = (y * msi.SIZE + x) * 4
        return tuple(rgba[i:i + 4])

    def test_size_format_and_transparent_corners(self):
        out = msi.make(self.jar, self.tmp / "icons" / msi.NAME)
        data = out.read_bytes()
        self.assertEqual(data[:8], b"\x89PNG\r\n\x1a\n")
        self.assertEqual(struct.unpack(">IIBB", data[16:26]), (256, 256, 8, 6))  # 256 x 256, 8-bit RGBA
        w, h, rgba = msi.png_decode(data)
        self.assertEqual((w, h, len(rgba)), (256, 256, 256 * 256 * 4))
        self.assertEqual(self.pixel(rgba, 0, 0)[3], 0)
        self.assertEqual(self.pixel(rgba, 255, 255)[3], 0)
        self.assertEqual(self.pixel(rgba, 128, 4)[3], 0)  # above the cube

    def test_three_distinct_faces_with_vanilla_shading(self):
        _, _, rgba = msi.png_decode(msi.make(self.jar, self.tmp / msi.NAME).read_bytes())
        # face centres of the unit cube projected onto the icon (top, left = front, right = side)
        top = self.pixel(rgba, 128, 68)
        front = self.pixel(rgba, 76, 158)
        side = self.pixel(rgba, 180, 158)
        self.assertEqual(top[3], 255)
        self.assertEqual(front[3], 255)
        self.assertEqual(side[3], 255)
        for got, colour, k in ((top, TOP, 1.0), (front, FRONT, 0.8), (side, SIDE, 0.6)):
            for c in range(3):
                self.assertLessEqual(abs(got[c] - int(colour[c] * k)), 1, (got, colour, k))
        self.assertEqual(len({top[:3], front[:3], side[:3]}), 3)

    def test_filtered_png_round_trip(self):
        rgba = bytes(range(256)) * 2 + bytes(range(255, -1, -1)) * 2  # 1024 bytes = 16 x 16 RGBA
        w, h, back = msi.png_decode(filtered_png(16, 16, rgba))
        self.assertEqual((w, h, back), (16, 16, rgba))

    def test_missing_texture_raises_load_error(self):
        textures = dict(self.textures)
        del textures["crafting_table_side"]
        jar = fake_jar(self.tmp / "partial.jar", textures)
        with self.assertRaises(KeyError):
            msi.make(jar, self.tmp / "x.png")
        self.assertFalse((self.tmp / "x.png").exists())

    def test_ensure_skips_with_a_warning_and_keeps_an_existing_icon(self):
        out = self.tmp / "gib" / msi.NAME
        self.assertIsNone(msi.ensure(self.tmp / "no-such.jar", out))  # no assets: a warning, no file, no exception
        self.assertFalse(out.exists())
        self.assertEqual(msi.ensure(self.jar, out), out)
        self.assertTrue(out.is_file())
        out.write_bytes(b"own art")  # an icon that is there is never replaced
        self.assertEqual(msi.ensure(self.jar, out), out)
        self.assertEqual(out.read_bytes(), b"own art")


if __name__ == "__main__":
    unittest.main()
