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

    RUSTC_A = "rustc 1.90.0" + chr(10) + "commit-hash: aaa" + chr(10) + "host: x86_64-unknown-linux-gnu" + chr(10) + "release: 1.90.0" + chr(10) + "LLVM version: 20.1.0" + chr(10)
    RUSTC_B = RUSTC_A.replace("20.1.0", "21.1.0").replace("aaa", "bbb")

    def test_rustc_key_keeps_release_hash_and_llvm(self):
        self.assertEqual(cross_build.rustc_key(self.RUSTC_A), "commit-hash: aaa" + chr(10) + "release: 1.90.0" + chr(10) + "LLVM version: 20.1.0")
        self.assertIsNone(cross_build.rustc_key(None))
        self.assertIsNone(cross_build.rustc_key("garbage"))

    def test_other_rustc_builds_without_pgo(self):
        use, warns = cross_build.pgo_check({"rustc": self.RUSTC_A}, self.RUSTC_B, 5)
        self.assertFalse(use)
        self.assertTrue(any("WITHOUT PGO" in w for w in warns))

    def test_same_rustc_uses_the_profile_quietly(self):
        self.assertEqual(cross_build.pgo_check({"rustc": self.RUSTC_A}, self.RUSTC_A, 5), (True, []))
        self.assertEqual(cross_build.pgo_check({"rustc": self.RUSTC_A}, self.RUSTC_A, None), (True, []))

    def test_unknown_rustc_uses_the_profile_with_a_warning(self):
        use, warns = cross_build.pgo_check({}, self.RUSTC_A, 0)  # an old sidecar without a record
        self.assertTrue(use and len(warns) == 1)
        use, warns = cross_build.pgo_check({"rustc": self.RUSTC_A}, None, 0)  # the VM did not answer
        self.assertTrue(use and len(warns) == 1)

    def test_an_old_profile_warns_past_the_threshold(self):
        n = cross_build.PGO_STALE_COMMITS
        self.assertEqual(cross_build.pgo_check({"rustc": self.RUSTC_A}, self.RUSTC_A, n), (True, []))
        use, warns = cross_build.pgo_check({"rustc": self.RUSTC_A}, self.RUSTC_A, n + 1)
        self.assertTrue(use and any("commits older" in w for w in warns))

    def test_commits_since_without_a_commit_is_none(self):
        self.assertIsNone(cross_build.commits_since(None, "HEAD"))
        self.assertIsNone(cross_build.commits_since("0" * 40, "HEAD"))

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
