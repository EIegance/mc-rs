"""Tests for rig_creative.py (the look rigs' world must be creative, or the server pulls the pinned camera body back).

Run: python -I tools/scripts/test_rig_creative.py
"""
import gzip
import os
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import rig_creative as rc  # noqa: E402


def tag(name: bytes, v: int) -> bytes:
    return bytes([3]) + len(name).to_bytes(2, "big") + name + v.to_bytes(4, "big")


LEVEL = b"\x0a\x00\x00" + tag(b"GameType", 0) + tag(b"Other", 7) + tag(b"playerGameType", 0) + b"\x00"


class MakeCreative(unittest.TestCase):
    def test_both_game_modes_become_creative_and_nothing_else_moves(self):
        out = rc.make_creative(LEVEL)
        self.assertEqual(out, b"\x0a\x00\x00" + tag(b"GameType", 1) + tag(b"Other", 7) + tag(b"playerGameType", 1) + b"\x00")

    def test_a_world_without_a_player_tag_is_not_an_error(self):
        raw = b"\x0a\x00\x00" + tag(b"GameType", 0) + b"\x00"
        self.assertEqual(rc.make_creative(raw), b"\x0a\x00\x00" + tag(b"GameType", 1) + b"\x00")

    def test_the_file_is_rewritten_unless_the_survival_switch_is_set(self):
        with tempfile.TemporaryDirectory() as t:
            f = Path(t) / "level.dat"
            f.write_bytes(gzip.compress(LEVEL))
            os.environ["MC_RIG_SURVIVAL"] = "1"
            try:
                self.assertFalse(rc.creative_world(Path(t)))
                self.assertEqual(gzip.decompress(f.read_bytes()), LEVEL)
            finally:
                del os.environ["MC_RIG_SURVIVAL"]
            self.assertTrue(rc.creative_world(Path(t)))
            self.assertEqual(gzip.decompress(f.read_bytes()), rc.make_creative(LEVEL))

    def test_a_save_without_level_dat_is_left_alone(self):
        with tempfile.TemporaryDirectory() as t:
            self.assertFalse(rc.creative_world(Path(t)))


if __name__ == "__main__":
    unittest.main()
