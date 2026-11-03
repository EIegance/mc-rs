"""Tests for nightly_install.py (QUEUE HZW-5): the crontab line and the idempotent merge / removal. No VM is touched."""
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import nightly_install as ni  # noqa: E402


class Line(unittest.TestCase):
    def test_default_is_0900_utc(self):
        self.assertTrue(ni.cron_line().startswith("0 9 * * * python3 -I $HOME/mcwt/nightly/nightly.py"))
        self.assertTrue(ni.cron_line().endswith(ni.MARK))

    def test_minutes_and_hours(self):
        self.assertTrue(ni.cron_line("23:05").startswith("5 23 * * *"))

    def test_bad_times(self):
        for bad in ("9", "24:00", "09:60", "ab:cd"):
            with self.assertRaises(SystemExit):
                ni.cron_line(bad)


class Merge(unittest.TestCase):
    def test_empty_crontab(self):
        line = ni.cron_line()
        self.assertEqual(ni.merge_crontab("", line), line + "\n")

    def test_appends_to_other_lines(self):
        existing = "30 2 * * * /usr/bin/backup\n"
        out = ni.merge_crontab(existing, ni.cron_line())
        self.assertEqual(out, existing + ni.cron_line() + "\n")

    def test_idempotent(self):
        once = ni.merge_crontab("30 2 * * * /usr/bin/backup\n", ni.cron_line())
        self.assertEqual(ni.merge_crontab(once, ni.cron_line()), once)
        self.assertEqual(ni.normal_crontab(once), once)

    def test_replaces_in_place_and_drops_duplicates(self):
        old = ni.cron_line("03:00")
        existing = "a\n" + old + "\nb\n" + old + "\n"
        out = ni.merge_crontab(existing, ni.cron_line())
        self.assertEqual(out, "a\n" + ni.cron_line() + "\nb\n")
        self.assertEqual(out.count(ni.MARK), 1)

    def test_normal_of_empty_is_empty(self):
        self.assertEqual(ni.normal_crontab("  \n"), "")
        self.assertEqual(ni.normal_crontab("x"), "x\n")


class Remove(unittest.TestCase):
    def test_removes_only_the_marked_line(self):
        existing = "30 2 * * * /usr/bin/backup\n" + ni.cron_line() + "\n"
        self.assertEqual(ni.remove_crontab(existing), "30 2 * * * /usr/bin/backup\n")

    def test_only_nightly_leaves_empty(self):
        self.assertEqual(ni.remove_crontab(ni.cron_line() + "\n"), "")

    def test_remove_then_merge_gives_back_the_line(self):
        base = "30 2 * * * /usr/bin/backup\n"
        installed = ni.merge_crontab(base, ni.cron_line())
        self.assertEqual(ni.merge_crontab(ni.remove_crontab(installed), ni.cron_line()), installed)


if __name__ == "__main__":
    unittest.main()
