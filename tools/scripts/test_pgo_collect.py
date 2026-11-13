"""Tests of the PGO helpers (cross_build.py --pgo / --pgo-gen, pgo_collect.py): the parts that need no VM or game."""
import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import cross_build  # noqa: E402
import pgo_collect  # noqa: E402


class PgoTests(unittest.TestCase):
    def test_use_flags_name_the_profile(self):
        f = cross_build.PGO_USE_FLAGS.format(path="$HOME/mcwt/pgo/abc.profdata")
        self.assertIn("-Cprofile-use=$HOME/mcwt/pgo/abc.profdata", f)
        self.assertNotIn("profile-generate", f)

    def test_note_of_a_missing_or_broken_sidecar_is_empty(self):
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / "mc.profdata"
            self.assertEqual(cross_build.pgo_note(p), {})
            Path(str(p) + ".json").write_text("{not json")
            self.assertEqual(cross_build.pgo_note(p), {})
            Path(str(p) + ".json").write_text(json.dumps({"commit": "abc"}))
            self.assertEqual(cross_build.pgo_note(p)["commit"], "abc")

    def test_final_tick_line_is_parsed(self):
        with tempfile.TemporaryDirectory() as d:
            files = Path(d) / "files"
            files.mkdir()
            (Path(d) / "files.server.log").write_text(
                "[tickstat] 100 ticks, mean 1.00 ms, p95 2.00 ms, p99 3.00 ms, max 4.00 ms; 1 players; memory 5\n"
                "[final] 1200 ticks, mean 2.50 ms, p95 4.00 ms, p99 6.00 ms, max 9.00 ms; 1 players; memory 5\n")
            self.assertEqual(pgo_collect.final_tick(files), (1200, 2.5, 4.0, 6.0, 9.0))
            self.assertIsNone(pgo_collect.final_tick(Path(d) / "other"))

    def test_server_properties_flat_and_generated(self):
        flat = pgo_collect.server_props(16, 4242, True, False)
        self.assertIn("level-type=FLAT", flat)
        self.assertIn("spawn-monsters=false", flat)
        gen = pgo_collect.server_props(12, 9001, False, True)
        self.assertNotIn("FLAT", gen)
        self.assertIn("spawn-monsters=true", gen)


if __name__ == "__main__":
    unittest.main()
