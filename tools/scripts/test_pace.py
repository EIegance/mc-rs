#!/usr/bin/env python3
"""Tests of pace.py."""
import datetime
import io
import sys
import unittest
from contextlib import redirect_stdout
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import pace  # noqa: E402

UTC = datetime.timezone.utc


class Pace(unittest.TestCase):
    def test_next_reset_is_tuesday_0300_utc(self):
        for now, want in [(datetime.datetime(2026, 11, 10, 12, tzinfo=UTC), datetime.datetime(2026, 11, 17, 3, tzinfo=UTC)),  # Tue after 03:00
                          (datetime.datetime(2026, 11, 10, 2, tzinfo=UTC), datetime.datetime(2026, 11, 10, 3, tzinfo=UTC)),
                          (datetime.datetime(2026, 11, 11, 0, tzinfo=UTC), datetime.datetime(2026, 11, 17, 3, tzinfo=UTC)),
                          (datetime.datetime(2026, 11, 10, 3, tzinfo=UTC), datetime.datetime(2026, 11, 17, 3, tzinfo=UTC))]:
            self.assertEqual(pace.next_reset(now), want)
            self.assertEqual(want.weekday(), 1)

    def test_week_start_line_is_zero_and_the_end_is_the_target(self):
        start = datetime.datetime(2026, 11, 10, 3, 0, 1, tzinfo=UTC)
        v, line, hours, rate, margin = pace.check(0.0, start)
        self.assertAlmostEqual(line, 0.0, delta=0.01)
        near_end = datetime.datetime(2026, 11, 17, 2, 0, tzinfo=UTC)
        self.assertAlmostEqual(pace.check(50, near_end)[1], pace.TARGET - pace.TARGET / 168, places=3)

    def test_go_and_hold(self):
        now = datetime.datetime(2026, 11, 13, 15, tzinfo=UTC)  # 83 h of 168 left: line = 99.9 - 0.5946 x 84 ~ 49.95
        self.assertEqual(pace.check(40, now)[0], "GO")
        self.assertEqual(pace.check(60, now)[0], "HOLD")
        self.assertEqual(pace.check(pace.check(0, now)[1], now)[0], "GO")  # exactly on the line is GO

    def test_rate_override(self):
        now = datetime.datetime(2026, 11, 16, 3, tzinfo=UTC)  # 24 h left
        self.assertAlmostEqual(pace.check(0, now, rate=0.8)[1], 99.9 - 0.8 * 24, places=3)

    def test_first_todo(self):
        q = "| # | Item | Size | Model | Status |\n|---|---|---|---|---|\n| A | done thing | S | b | landed x |\n| B | next one | S | b | todo |\n| C | later | S | b | todo |\n"
        self.assertEqual(pace.first_todo(q), "B: next one")
        self.assertIsNone(pace.first_todo("nothing\n"))
        self.assertIsNone(pace.first_todo(""))

    def test_main_prints_one_line(self):
        with tempfile_queue("| B | next one | S | b | todo |\n") as qp:
            buf = io.StringIO()
            with redirect_stdout(buf):
                self.assertEqual(pace.main(["70", "--now", "2026-11-12T00:00:00", "--queue", qp]), 0)
        out = buf.getvalue()
        self.assertEqual(out.count("\n"), 1)
        self.assertTrue(out.startswith("HOLD:"))
        self.assertIn("next: B: next one", out)


class tempfile_queue:
    def __init__(self, text):
        self.text = text

    def __enter__(self):
        import tempfile
        self.td = tempfile.TemporaryDirectory()
        p = Path(self.td.name, "QUEUE.md")
        p.write_text(self.text, encoding="utf-8")
        return str(p)

    def __exit__(self, *a):
        self.td.cleanup()


if __name__ == "__main__":
    unittest.main()
