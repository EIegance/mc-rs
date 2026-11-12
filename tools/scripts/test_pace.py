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
    def test_next_reset_is_wednesday_0300_utc(self):
        for now, want in [(datetime.datetime(2026, 11, 11, 12, tzinfo=UTC), datetime.datetime(2026, 11, 18, 3, tzinfo=UTC)),  # Wed after 03:00
                          (datetime.datetime(2026, 11, 11, 2, tzinfo=UTC), datetime.datetime(2026, 11, 11, 3, tzinfo=UTC)),
                          (datetime.datetime(2026, 11, 12, 0, tzinfo=UTC), datetime.datetime(2026, 11, 18, 3, tzinfo=UTC)),
                          (datetime.datetime(2026, 11, 11, 3, tzinfo=UTC), datetime.datetime(2026, 11, 18, 3, tzinfo=UTC)),
                          (datetime.datetime(2026, 11, 10, 20, tzinfo=UTC), datetime.datetime(2026, 11, 11, 3, tzinfo=UTC))]:
            self.assertEqual(pace.next_reset(now), want)
            self.assertEqual(want.weekday(), 2)

    def test_reset_argument_wins_and_rolls_forward(self):
        r = pace.parse_iso("2026-11-18T03:00:00Z")
        self.assertEqual(r, datetime.datetime(2026, 11, 18, 3, tzinfo=UTC))
        self.assertEqual(pace.parse_iso("2026-11-17T20:00:00-07:00"), datetime.datetime(2026, 11, 18, 3, tzinfo=UTC))
        now = datetime.datetime(2026, 11, 14, 12, tzinfo=UTC)
        self.assertEqual(pace.next_reset(now, r), r)
        odd = pace.parse_iso("2026-11-18T09:30:00Z")  # a reset time that is not Wed 03:00 is honoured
        self.assertEqual(pace.next_reset(now, odd), odd)
        past = pace.parse_iso("2026-11-04T03:00:00Z")  # a past resetsAt rolls forward in whole weeks
        self.assertEqual(pace.next_reset(now, past), datetime.datetime(2026, 11, 18, 3, tzinfo=UTC))
        self.assertEqual(pace.next_reset(datetime.datetime(2026, 11, 18, 3, tzinfo=UTC), past), datetime.datetime(2026, 11, 25, 3, tzinfo=UTC))

    def test_week_start_line_is_zero_and_the_end_is_the_target(self):
        start = datetime.datetime(2026, 11, 11, 3, 0, 1, tzinfo=UTC)
        v, line, hours, rate, margin = pace.check(0.0, start)
        self.assertAlmostEqual(line, 0.0, delta=0.01)
        near_end = datetime.datetime(2026, 11, 18, 2, 0, tzinfo=UTC)
        self.assertAlmostEqual(pace.check(50, near_end)[1], pace.TARGET - pace.TARGET / 168, places=3)

    def test_burn_target_by_a_date(self):
        reset = pace.parse_iso("2026-11-18T03:00:00Z")  # week start Wed 11-11 03:00
        by = pace.parse_iso("2026-11-14T03:00:00Z")  # 72 h window
        now = datetime.datetime(2026, 11, 12, 15, tzinfo=UTC)  # 36 h in, 36 h to go: halfway
        v, line, hours, rate, margin = pace.check(40, now, reset=reset, target=100.0, by=by)
        self.assertAlmostEqual(line, 50.0, places=3)
        self.assertAlmostEqual(hours, 36.0, places=3)
        self.assertEqual(v, "GO")
        self.assertEqual(pace.check(60, now, reset=reset, target=100.0, by=by)[0], "HOLD")
        after = datetime.datetime(2026, 11, 15, 0, tzinfo=UTC)  # past the date: the line stays at the target
        self.assertAlmostEqual(pace.check(90, after, reset=reset, target=100.0, by=by)[1], 100.0)
        self.assertEqual(pace.check(90, after, reset=reset, target=100.0, by=by)[0], "GO")
        # target without --by only replaces 99.9
        self.assertAlmostEqual(pace.check(0, datetime.datetime(2026, 11, 11, 3, 0, 1, tzinfo=UTC), target=80.0)[1], 0.0, delta=0.01)

    def test_go_and_hold(self):
        now = datetime.datetime(2026, 11, 14, 15, tzinfo=UTC)  # 84 h of 168 left: line = 99.9 - 0.5946 x 84 ~ 49.95
        self.assertEqual(pace.check(40, now)[0], "GO")
        self.assertEqual(pace.check(60, now)[0], "HOLD")
        self.assertEqual(pace.check(pace.check(0, now)[1], now)[0], "GO")  # exactly on the line is GO

    def test_rate_override(self):
        now = datetime.datetime(2026, 11, 17, 3, tzinfo=UTC)  # 24 h left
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

    def test_main_reset_and_target_args(self):
        buf = io.StringIO()
        with redirect_stdout(buf):
            pace.main(["30", "--now", "2026-11-12T15:00:00", "--reset", "2026-11-18T03:00:00Z", "--target", "100",
                       "--by", "2026-11-14T03:00:00", "--queue", "none.md"])
        self.assertTrue(buf.getvalue().startswith("GO:"), buf.getvalue())
        self.assertIn("target time", buf.getvalue())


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
