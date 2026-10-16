"""Unit tests of screens.py's verdicts (the gate: exit code and the final SCREENS line):  python -I tools/scripts/test_screens.py"""
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import screens as sc  # noqa: E402


class Summary(unittest.TestCase):
    def test_all_matching_is_ok_and_exit_zero(self):
        self.assertEqual(sc.summary([("a", True), ("b", True), ("c", True)]), ("SCREENS OK 3/3", 0))

    def test_one_failure_names_it_and_exits_one(self):
        self.assertEqual(sc.summary([("a", True), ("b", False), ("c", True)]), ("SCREENS FAILED 1 of 3: b", 1))

    def test_several_failures_are_all_named_in_order(self):
        line, rc = sc.summary([("a", False), ("b", True), ("c", False), ("d", True)])
        self.assertEqual((line, rc), ("SCREENS FAILED 2 of 4: a, c", 1))

    def test_no_scenes_is_a_failure(self):
        self.assertEqual(sc.summary([]), ("SCREENS FAILED 0 of 0: no scenes", 1))


class Fixture(unittest.TestCase):
    """A scratch GOLD / RUN / SCENES layout: the module globals point into it for the duration of a test."""

    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        root = Path(self._tmp.name)
        self.gold, self.run, self.scenes = root / "gold", root / "run", root / "scenes"
        for d in (self.gold, self.run, self.scenes):
            d.mkdir()
        self._saved = (sc.GOLD, sc.GOLD_SHARED, sc.RUN, sc.SCENES, sc.VERBOSE)
        sc.GOLD, sc.GOLD_SHARED, sc.RUN, sc.SCENES, sc.VERBOSE = self.gold, self.gold, self.run, self.scenes, False

    def tearDown(self):
        sc.GOLD, sc.GOLD_SHARED, sc.RUN, sc.SCENES, sc.VERBOSE = self._saved
        self._tmp.cleanup()

    def outline(self, name, lines, log):
        (self.gold / name).mkdir(parents=True, exist_ok=True)
        (self.run / name).mkdir(parents=True, exist_ok=True)
        (self.gold / name / "outline.txt").write_text("".join(f"{x} 1 1 4 0 0 0 0 0 0 0\n" for x in range(lines)), encoding="utf-8")
        if log is not None:
            (self.run / name / "rust.log").write_text(log, encoding="utf-8")
        (self.scenes / f"{name}.txt").write_text(f"world=w\noutlinedump=0,0,0,1,1,1\n", encoding="utf-8")


class OutlineDump(Fixture):
    def test_every_block_compared_and_none_different_passes(self):
        self.outline("o1", 3, "outline dump: 3 blocks, 0 different\nmc-client: saved\n")
        self.assertTrue(sc.diff_outline("o1"))

    def test_a_block_left_out_of_the_comparison_fails(self):
        self.outline("o2", 3, "outline dump: 2 blocks, 0 different\n")
        self.assertFalse(sc.diff_outline("o2"))

    def test_a_different_block_fails(self):
        self.outline("o3", 3, "outline: (1,1,1) block 4:0 ours None original [0.0]\noutline dump: 3 blocks, 1 different\n")
        self.assertFalse(sc.diff_outline("o3"))

    def test_notes_are_not_failures(self):
        self.outline("o4", 3, "outline note: (1,1,1) block 65:0 keeps earlier bounds\noutline dump: 3 blocks, 0 different\n")
        self.assertTrue(sc.diff_outline("o4"))

    def test_a_crashed_client_without_summary_fails(self):
        self.outline("o5", 3, "thread panicked\n")
        self.assertFalse(sc.diff_outline("o5"))

    def test_missing_rust_log_fails(self):
        self.outline("o6", 3, None)
        self.assertFalse(sc.diff_outline("o6"))

    def test_diff_scene_dispatches_outlinedump_scenes(self):
        self.outline("o7", 2, "outline dump: 2 blocks, 0 different\n")
        self.assertTrue(sc.diff_scene("o7", 0))


class PixelScenes(Fixture):
    def test_missing_render_and_oracle_fail_without_crashing(self):
        (self.scenes / "p1.txt").write_text("seed=1\n", encoding="utf-8")
        self.assertFalse(sc.diff_scene("p1", 0))
        (self.gold / "p1").mkdir()
        (self.gold / "p1" / "vanilla.png").write_bytes(b"")
        self.assertFalse(sc.diff_scene("p1", 0))


if __name__ == "__main__":
    unittest.main()
