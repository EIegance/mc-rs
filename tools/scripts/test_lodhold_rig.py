"""Unit tests of lodhold_rig.py's picture metrics (clear px, flash px) and its scene arguments:  python -I tools/scripts/test_lodhold_rig.py"""
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import lodhold_rig as rig  # noqa: E402

W, H = 8, 8


def image(colour):
    return bytes(colour) * (W * H)


def with_px(base, x, y, colour):
    b = bytearray(base)
    i = (y * W + x) * 3
    b[i:i + 3] = bytes(colour)
    return bytes(b)


GROUND = (90, 120, 60)
SKY = (191, 217, 255)
RED = (250, 10, 10)


class Metrics(unittest.TestCase):
    def test_clear_px_counts_the_sky_colour_only(self):
        self.assertEqual(rig.clear_px(W, H, image(GROUND)), 0)
        self.assertEqual(rig.clear_px(W, H, image(SKY)), W * H, "every sampled pixel, scaled back up")
        self.assertEqual(rig.clear_px(W, H, image((60, 80, 200))), 0, "water is not the sky")

    def test_flash_px_sees_a_one_frame_excursion_and_nothing_else(self):
        still = image(GROUND)
        flash = with_px(still, 0, 0, RED)
        self.assertEqual(rig.flash_px(still, flash, still, W, H, 20), 4, "one sampled pixel (x4)")
        self.assertEqual(rig.flash_px(still, still, still, W, H, 20), 0, "a still picture")
        # a step that stays (a pan, a pop that remains) is not a flash: the next picture agrees with the current one
        self.assertEqual(rig.flash_px(still, flash, flash, W, H, 20), 0)
        # a step to a third colour: previous and next disagree
        self.assertEqual(rig.flash_px(still, flash, with_px(still, 0, 0, (10, 10, 250)), W, H, 20), 0)
        # a small change is under the threshold
        self.assertEqual(rig.flash_px(still, with_px(still, 0, 0, (95, 125, 65)), still, W, H, 20), 0)
        # a pixel off the 2 x 2 sampling grid is not looked at
        self.assertEqual(rig.flash_px(still, with_px(still, 1, 1, RED), still, W, H, 20), 0)


class Diff(unittest.TestCase):
    def test_diff_px_counts_the_sampled_pixels_that_differ(self):
        still = image(GROUND)
        self.assertEqual(rig.diff_px(still, still, W, H, 30), 0)
        self.assertEqual(rig.diff_px(still, with_px(still, 2, 2, RED), W, H, 30), 4)
        self.assertEqual(rig.diff_px(still, with_px(still, 2, 2, (100, 125, 65)), W, H, 30), 0, "under the threshold")
        self.assertEqual(rig.diff_px(still, image(RED), W, H, 30), W * H, "every sampled pixel, scaled back up")


class Scenes(unittest.TestCase):
    def test_the_scenes_are_known(self):
        text = Path(rig.__file__).read_text(encoding="utf-8")
        for scene in ("fly", "tp", "back", "vert", "rd"):
            self.assertIn(f'"{scene}"', text)



class Pops(unittest.TestCase):
    def test_a_block_that_steps_and_stays_is_a_pop_a_fading_one_is_not(self):
        w, h = 16, 8
        a = bytes(GROUND) * (w * h)
        b = bytearray(a)
        for yy in range(8):
            for xx in range(8):
                i = (yy * w + xx) * 3
                b[i:i + 3] = bytes(RED)
        b = bytes(b)
        ma, mb = rig.block_means(w, h, a), rig.block_means(w, h, b)
        self.assertEqual(len(ma), 2)
        self.assertEqual(rig.pop_blocks(ma, mb, mb, 6), 1, "a hard switch: the left block changes at once and stays")
        self.assertEqual(rig.pop_blocks(ma, mb, ma, 6), 0, "a one-frame flash is not a pop")
        self.assertEqual(rig.pop_blocks(ma, ma, ma, 6), 0)
        # a dithered fade: one pixel of the 64 a frame
        c = bytearray(a)
        c[0:3] = bytes(RED)
        mc = rig.block_means(w, h, bytes(c))
        self.assertEqual(rig.pop_blocks(ma, mc, mc, 6), 0, "a dithered step moves the block mean by a 64th")
        self.assertEqual(len(rig.block_means(w, h, a, rows_to=0.5)), 0, "the top half of an 8-row picture holds no whole block")

if __name__ == "__main__":
    unittest.main()
