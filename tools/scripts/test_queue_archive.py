#!/usr/bin/env python3
"""Tests of queue_archive.py (pure `archive` + the file round trip in a temp dir)."""
import datetime
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import queue_archive as qa  # noqa: E402

TODAY = datetime.date(2026, 11, 10)
QUEUE = """# Work queue (ranked)

Intro line.

## Fresh table (2026-11-09)
| # | Item | Size | Model | Status |
|---|---|---|---|---|
| A-1 | open thing | S | builder | todo |
| A-2 | finished thing | S | builder | landed abc123 |
| A-3 | dropped thing | S | builder | **dropped** (user) |
| A-4 | half | S | builder | PARTLY: landed abc, rest todo |

## All closed (2026-11-09)
| # | Item | Size | Model | Status |
|---|---|---|---|---|
| B-1 | one | S | builder | done |
| B-2 | two | S | builder | landed def |

## Old notes (2026-10-01)
- an old bullet without any open row

## Old with an open row (2026-10-01)
| # | Item | Size | Model | Status |
|---|---|---|---|---|
| C-1 | still wanted | S | builder | todo |

## Old table, id then status (2026-11-09)
| # | Item | Size | Model | Notes |
|---|---|---|---|---|
| Q1 | landed 30643d28. Was: a crash | | | note |
| Q2 | open question | | | |
"""


class Archive(unittest.TestCase):
    def run_it(self, text=QUEUE, existing=""):
        return qa.archive(text, existing, TODAY, 14)

    def test_closed_rows_move_open_stay(self):
        q, a, n = self.run_it()
        for keep in ("A-1", "A-4", "C-1", "Q2", "Intro line.", "# Work queue (ranked)"):
            self.assertIn(keep, q)
        for gone in ("A-2", "A-3", "B-1", "B-2", "Q1 "):
            self.assertNotIn(gone, q)
            self.assertIn(gone, a)

    def test_rows_are_verbatim(self):
        _, a, _ = self.run_it()
        self.assertIn("| A-2 | finished thing | S | builder | landed abc123 |", a)

    def test_fully_closed_section_goes_whole(self):
        q, a, _ = self.run_it()
        self.assertNotIn("## All closed", q)
        self.assertIn("## All closed", a)

    def test_stale_section_without_open_rows_goes_whole(self):
        q, a, _ = self.run_it()
        self.assertNotIn("Old notes", q)
        self.assertIn("an old bullet", a)
        self.assertIn("Old with an open row", q)

    def test_stale_off(self):
        q, _, _ = qa.archive(QUEUE, "", TODAY, 0)
        self.assertIn("Old notes", q)

    def test_idempotent(self):
        q, a, _ = self.run_it()
        q2, a2, n2 = self.run_it(q, a)
        self.assertEqual((q2, a2, n2), (q, "", 0))

    def test_existing_archive_rows_not_added_twice(self):
        _, a, _ = self.run_it()
        _, a2, _ = self.run_it(QUEUE, a)
        self.assertEqual(a2, "")

    def test_empty_and_header_only(self):
        self.assertEqual(qa.archive("", "", TODAY)[2], 0)
        self.assertEqual(qa.archive("# Q\n", "", TODAY)[0], "# Q\n")

    def test_status_cell(self):
        self.assertIsNone(qa.status_cell("|---|---|"))
        self.assertEqual(qa.status_cell("| a | b | landed x |"), "landed x")


class Files(unittest.TestCase):
    def test_main_round_trip(self):
        with tempfile.TemporaryDirectory() as td:
            q, out = Path(td, "QUEUE.md"), Path(td, "history", "queue-x.md")
            q.write_text(QUEUE, encoding="utf-8")
            self.assertEqual(qa.main(["--queue", str(q), "--out", str(out)]), 0)
            self.assertIn("A-2", out.read_text(encoding="utf-8"))
            self.assertNotIn("A-2", q.read_text(encoding="utf-8"))
            before = out.read_text(encoding="utf-8")
            qa.main(["--queue", str(q), "--out", str(out)])  # second run: nothing new, archive untouched
            self.assertEqual(out.read_text(encoding="utf-8"), before)

    def test_dry_run_writes_nothing(self):
        with tempfile.TemporaryDirectory() as td:
            q, out = Path(td, "QUEUE.md"), Path(td, "a.md")
            q.write_text(QUEUE, encoding="utf-8")
            qa.main(["--queue", str(q), "--out", str(out), "--dry-run"])
            self.assertFalse(out.exists())
            self.assertEqual(q.read_text(encoding="utf-8"), QUEUE)


if __name__ == "__main__":
    unittest.main()
