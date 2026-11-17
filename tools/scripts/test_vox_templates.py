#!/usr/bin/env python3
"""Tests of vox_templates.py: the box layouts, the PNG codec, the six pictures it writes."""
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import vox_templates as vt  # noqa: E402


class Layout(unittest.TestCase):
    def test_a_cube_unwrap_tiles_without_overlap(self):
        for box in (vt.HEAD, vt.NOSE, vt.HAT, vt.ROBE):
            seen = set()
            for name, (x, y, w, h) in vt.cube_regions(*box).items():
                self.assertGreaterEqual(x, 0, (box, name))
                self.assertGreaterEqual(y, 0, (box, name))
                self.assertLessEqual(x + w, vt.SIZE, (box, name))
                self.assertLessEqual(y + h, vt.SIZE, (box, name))
                for yy in range(y, y + h):
                    for xx in range(x, x + w):
                        self.assertNotIn((xx, yy), seen, (box, name))
                        seen.add((xx, yy))

    def test_the_hat_sits_beside_the_head_and_the_front_is_where_the_game_reads_it(self):
        # (mc_model::defs::villager: head tex 0,0; the hat is the same box at 32,0; the robe at 0,38; the nose at 24,0)
        self.assertEqual(vt.cube_regions(*vt.HEAD)["FRONT"], (8, 8, 8, 10))
        self.assertEqual(vt.cube_regions(*vt.HAT)["FRONT"], (40, 8, 8, 10))
        self.assertEqual(vt.cube_regions(*vt.ROBE)["FRONT"], (6, 44, 8, 18))
        self.assertEqual(vt.cube_regions(*vt.NOSE)["FRONT"], (26, 2, 2, 4))
        head_right = max(x + w for x, y, w, h in vt.cube_regions(*vt.HEAD).values())
        hat_left = min(x for x, y, w, h in vt.cube_regions(*vt.HAT).values())
        self.assertLessEqual(head_right, hat_left)

    def test_every_face_has_a_colour_and_a_glyph(self):
        for n in vt.FACE_NAMES:
            self.assertIn(n, vt.COLOURS)
            self.assertEqual(len(vt._glyph(n[0])), 5)


class Codec(unittest.TestCase):
    def test_round_trip(self):
        rgba = bytes((i * 7) & 255 for i in range(8 * 4 * 4))
        w, h, back = vt.decode_png(vt.encode_png(8, 4, rgba))
        self.assertEqual((w, h, back), (8, 4, rgba))

    def test_garbage_is_refused(self):
        with self.assertRaises(ValueError):
            vt.decode_png(b"not a png")


class Make(unittest.TestCase):
    def test_writes_the_six_pictures_at_their_sizes(self):
        with tempfile.TemporaryDirectory() as d:
            paths = vt.make(Path(d) / "templates", None)
            self.assertEqual(sorted(p.name for p in paths), sorted(f"{n}_template{s}.png" for n in ("hat", "face", "badge") for s in ("", "_x8")))
            for p in paths:
                w, h, rgba = vt.decode_png(p.read_bytes())
                self.assertEqual((w, h), (64, 64) if not p.stem.endswith("_x8") else (512, 512))
                self.assertTrue(any(rgba[3::4]), p.name)

    def test_the_hat_guide_outlines_the_hat_front_and_leaves_the_rest_clear(self):
        c = vt.draw_small("hat", None)
        fx, fy, fw, fh = vt.cube_regions(*vt.HAT)["FRONT"]
        self.assertEqual(tuple(c.px[(fy * 64 + fx) * 4:(fy * 64 + fx) * 4 + 4]), (*vt.COLOURS["FRONT"], 255))
        # far from every box: transparent
        self.assertEqual(c.px[(60 * 64 + 60) * 4 + 3], 0)

    def test_a_base_texture_is_drawn_faintly(self):
        base = bytes([200, 100, 50, 255]) * (64 * 64)
        c = vt.draw_small("face", base)
        i = (40 * 64 + 40) * 4  # outside every face box
        self.assertEqual(c.px[i + 3], 70)

    def test_the_main_writes_to_out(self):
        with tempfile.TemporaryDirectory() as d:
            self.assertEqual(vt.main(["--out", str(Path(d) / "x"), "--no-base"]), 0)
            self.assertTrue((Path(d) / "x" / "badge_template.png").is_file())


if __name__ == "__main__":
    unittest.main()
