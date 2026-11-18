#!/usr/bin/env python3
"""Tests of land.py's screenshot pass: the check that the fetched cross build is the merged HEAD's (the pure part; the VM
build itself is not run here)."""
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import land  # noqa: E402

HEAD = "44b6b512f0123456789abcdef0123456789abcde"


class CrossProblem(unittest.TestCase):
    def test_the_build_of_head_is_ok(self):
        self.assertIsNone(land.cross_problem({"commit": HEAD, "dirty": False}, HEAD))

    def test_no_build_file(self):
        self.assertIn("no CROSS_BUILD.txt", land.cross_problem(None, HEAD))
        self.assertIn("no CROSS_BUILD.txt", land.cross_problem({}, HEAD))

    def test_another_commit_is_refused(self):
        why = land.cross_problem({"commit": "aaaaaaaa11111111", "dirty": False}, HEAD)
        self.assertIn("aaaaaaaa", why)
        self.assertIn(HEAD[:8], why)

    def test_a_dirty_tree_is_refused(self):
        self.assertIn("dirty", land.cross_problem({"commit": HEAD, "dirty": True}, HEAD))


if __name__ == "__main__":
    unittest.main()
