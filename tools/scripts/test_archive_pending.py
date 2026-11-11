#!/usr/bin/env python3
"""Tests of archive_pending.py: the pure plan and a round trip in a temp git repo (commit dates set with GIT_COMMITTER_DATE)."""
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import archive_pending as ap  # noqa: E402

NOW = 1_800_000_000  # a fixed "now"
DAY = 86400


class Plan(unittest.TestCase):
    def test_old_small_md_files_only(self):
        entries = [("old.md", 100, NOW - 8 * DAY), ("new.md", 100, NOW - 2 * DAY), ("big.md", 9000, NOW - 30 * DAY),
                   ("README.md", 10, NOW - 99 * DAY), ("x.txt", 10, NOW - 99 * DAY), ("untracked.md", 10, None)]
        self.assertEqual([n for n, _ in ap.plan(entries, NOW)], ["old.md"])

    def test_boundary_is_seven_days(self):
        self.assertEqual(ap.plan([("a.md", 1, NOW - 7 * DAY)], NOW), [])
        self.assertEqual(len(ap.plan([("a.md", 1, NOW - 7 * DAY - 1)], NOW)), 1)

    def test_month_comes_from_the_commit_date(self):
        # 2027-01-15 08:00 UTC = 1799999999 + ... use a known epoch: 1_000_000_000 = 2001-09-09
        self.assertEqual(ap.plan([("a.md", 1, 1_000_000_000)], NOW), [("a.md", "2001-09")])

    def test_empty(self):
        self.assertEqual(ap.plan([], NOW), [])


class RoundTrip(unittest.TestCase):
    def git(self, root, *a, date=None):
        env = dict(os.environ, GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@t", GIT_COMMITTER_NAME="t", GIT_COMMITTER_EMAIL="t@t")
        if date:
            env["GIT_COMMITTER_DATE"] = env["GIT_AUTHOR_DATE"] = date
        subprocess.run(["git", *a], cwd=root, check=True, capture_output=True, env=env)

    def test_moves_old_files_and_keeps_new_ones(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            self.git(root, "init", "-q")
            pend = root / "docs" / "decisions" / "pending"
            pend.mkdir(parents=True)
            (pend / "old.md").write_text("## old decision\nbody\n", encoding="utf-8")
            self.git(root, "add", "-A")
            self.git(root, "commit", "-q", "-m", "old", date="2026-10-01T12:00:00Z")
            (pend / "new.md").write_text("## new decision\n", encoding="utf-8")
            self.git(root, "add", "-A")
            self.git(root, "commit", "-q", "-m", "new", date="2026-11-09T12:00:00Z")
            now = 1_794_312_000  # 2026-11-10 12:00 UTC
            msgs = []
            n = ap.run(root, now=now, say=msgs.append)
            self.assertEqual(n, 1)
            self.assertFalse((pend / "old.md").exists())
            self.assertTrue((pend / "new.md").exists())
            arch = (root / "docs" / "decisions" / "archive" / "2026-10.md").read_text(encoding="utf-8")
            self.assertIn("## old.md", arch)
            self.assertIn("old decision", arch)
            self.assertEqual(ap.run(root, now=now, say=msgs.append), 0)  # nothing left to move

    def test_dry_run_and_no_pending_dir(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            self.git(root, "init", "-q")
            self.assertEqual(ap.run(root, now=NOW, say=lambda m: None), 0)
            self.assertEqual(ap.run(root, now=NOW, dry_run=True, say=lambda m: None), 0)


if __name__ == "__main__":
    unittest.main()
