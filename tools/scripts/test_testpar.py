#!/usr/bin/env python3
"""Unit tests for testpar's per-test hard timeout: the limit table and the kill of a test's whole process tree. The
"tests" here are tiny Python commands that sleep; no cargo, no VM.

Run: python -I tools/scripts/test_testpar.py
"""
import os
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import testpar  # noqa: E402

SLEEP = "import time; time.sleep(120)"


class ByBinary(unittest.TestCase):
    NAMES = ["oracle_breed", "oracle_attack", "oracle_breed_twice", "common_sense"]

    def test_pattern_selects_binaries_whose_name_contains_it(self):
        self.assertEqual(testpar.narrow_targets(self.NAMES, ["oracle_breed"]), ["oracle_breed", "oracle_breed_twice"])

    def test_the_test_part_after_the_colons_is_ignored(self):
        self.assertEqual(testpar.narrow_targets(self.NAMES, ["oracle_attack::hits_match"]), ["oracle_attack"])

    def test_several_patterns_and_none(self):
        self.assertEqual(testpar.narrow_targets(self.NAMES, ["oracle_attack", "common"]), ["common_sense", "oracle_attack"])
        self.assertEqual(testpar.narrow_targets(self.NAMES, ["no_such"]), [])

    @unittest.skipIf(os.name == "nt", "runs cargo metadata: the workspace check is for the Linux VM, never cargo on the PC")
    def test_the_real_workspace_lists_its_test_targets(self):
        names = testpar.test_target_names(testpar.ROOT, testpar.cargo_env())
        self.assertIn("oracle_breed", names)


def alive(pid):
    """True while the process exists (a zombie counts as gone: it has been killed)."""
    if os.name == "nt":
        out = subprocess.run(["tasklist", "/FI", f"PID eq {pid}", "/NH"], capture_output=True, text=True).stdout
        return str(pid) in out.split()
    try:
        os.kill(pid, 0)
    except OSError:
        return False
    try:
        with open(f"/proc/{pid}/stat") as f:
            return f.read().rsplit(")", 1)[1].split()[0] != "Z"
    except OSError:
        return True  # no /proc (not Linux): the signal probe says it exists


class Limits(unittest.TestCase):
    def test_profile_defaults(self):
        self.assertEqual(testpar.timeout_for("mc-core/lib::t", "release"), 600)
        self.assertEqual(testpar.timeout_for("mc-core/lib::t", "checked"), 1200)

    def test_soaks_get_the_long_limit(self):
        self.assertEqual(testpar.timeout_for("mc-server/oracle_soak::soak_matches_oracle", "checked"), 2400)
        self.assertEqual(testpar.timeout_for("mc-server/oracle_edgesoak::x", "release"), 2400)

    def test_mesh_bench_tests_get_the_long_limit(self):
        for t in ("level_slice_meshes_are_identical", "light_cache_meshes_are_identical", "fluid_cache_meshes_are_identical"):
            self.assertEqual(testpar.timeout_for(f"mc-client/mc-client::mesh_bench::{t}", "release"), 1500)
        self.assertEqual(testpar.timeout_for("mc-client/mc-client::other::t", "release"), 600)

    def test_override(self):
        self.assertEqual(testpar.timeout_for("mc-server/oracle_soak::x", "checked", 30), 30)
        self.assertIsNone(testpar.timeout_for("mc-core/lib::t", "release", 0))  # 0 = no limit


class Runner(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self._tmp.name)

    def tearDown(self):
        self._tmp.cleanup()

    def run_cmd(self, code, timeout):
        log = self.dir / "log.txt"
        with open(log, "w", encoding="utf-8") as f:
            rc, _, timed_out = testpar.run_limited([sys.executable, "-I", "-c", code], str(self.dir), dict(os.environ),
                                                   f, timeout)
        return rc, timed_out, log.read_text(encoding="utf-8")

    def test_finished_command_is_not_timed_out(self):
        rc, timed_out, log = self.run_cmd("print('done')", 60)
        self.assertEqual(rc, 0)
        self.assertFalse(timed_out)
        self.assertIn("done", log)
        self.assertNotIn("TIMEOUT", log)

    def test_sleeping_command_is_killed_at_the_limit(self):
        t0 = time.time()
        rc, timed_out, log = self.run_cmd(SLEEP, 1)
        self.assertTrue(timed_out)
        self.assertNotEqual(rc, 0)
        self.assertLess(time.time() - t0, 60)
        self.assertIn("TIMEOUT after 1 s", log)

    def test_whole_process_tree_is_killed(self):
        pidfile = self.dir / "child.pid"
        code = ("import subprocess, sys, time\n"
                f"p = subprocess.Popen([sys.executable, '-I', '-c', {SLEEP!r}])\n"
                f"open({str(pidfile)!r}, 'w').write(str(p.pid))\n"
                f"time.sleep(120)\n")
        rc, timed_out, _ = self.run_cmd(code, 5)
        self.assertTrue(timed_out)
        self.assertTrue(pidfile.exists(), "the grandchild never started")
        child = int(pidfile.read_text())
        for _ in range(50):  # the kill is asynchronous on Windows (taskkill returns once signalled)
            if not alive(child):
                break
            time.sleep(0.1)
        self.assertFalse(alive(child), f"grandchild {child} survived the timeout")


if __name__ == "__main__":
    unittest.main()
