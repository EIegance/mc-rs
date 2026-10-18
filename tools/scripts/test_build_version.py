"""Unit tests of buildver.py (version parsing, bump, BUILDS.md rows, zip names):  python -I tools/scripts/test_build_version.py"""
import datetime
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import buildver as bv  # noqa: E402

BUILDS_HEAD = """# Builds

| version | date UTC | commit | type | highlights |
|---|---|---|---|---|
| 0.6.0 | 2026-10-18 | 879323cf | personal | playtest-6 fixes |
"""


class Parse(unittest.TestCase):
    def test_plain_and_padded_versions(self):
        self.assertEqual(bv.parse("0.6.1"), (0, 6, 1))
        self.assertEqual(bv.parse("  0.6.1\n"), (0, 6, 1))
        self.assertEqual(bv.parse("10.20.300"), (10, 20, 300))

    def test_malformed_versions_are_refused(self):
        for bad in ["", "0.6", "0.6.1.2", "v0.6.1", "0.6.x", "0.06.1", "-1.0.0", "0.6.1-rc1", "0.6.1 0.6.2"]:
            with self.assertRaises(ValueError, msg=bad):
                bv.parse(bad)

    def test_normalise(self):
        self.assertEqual(bv.normalise(" 0.6.1\r\n"), "0.6.1")
        with self.assertRaises(ValueError):
            bv.normalise("0.6")


class Bump(unittest.TestCase):
    def test_patch_bump(self):
        self.assertEqual(bv.bump_patch("0.6.1"), "0.6.2")
        self.assertEqual(bv.bump_patch("0.6.9"), "0.6.10")
        self.assertEqual(bv.bump_patch("0.0.0"), "0.0.1")

    def test_minor_is_never_touched_by_a_patch_bump(self):
        self.assertEqual(bv.bump_patch("0.7.0"), "0.7.1")


class Rows(unittest.TestCase):
    def test_row_layout(self):
        row = bv.build_row("0.6.1", "2026-10-18", "879323cf", "personal", "fixes | stats")
        self.assertEqual(row, "| 0.6.1 | 2026-10-18 | 879323cf | personal | fixes / stats |")

    def test_empty_highlights_become_a_dash(self):
        self.assertTrue(bv.build_row("0.6.1", "2026-10-18", "879323cf", "portable", "  ").endswith("| portable | - |"))

    def test_unknown_kind_is_refused(self):
        with self.assertRaises(ValueError):
            bv.build_row("0.6.1", "2026-10-18", "879323cf", "friend", "x")

    def test_row_goes_after_the_last_table_row(self):
        row = bv.build_row("0.6.1", "2026-10-18", "abcdef12", "personal", "next")
        out = bv.add_row(BUILDS_HEAD, row).split("\n")
        self.assertEqual(out[-3], "| 0.6.0 | 2026-10-18 | 879323cf | personal | playtest-6 fixes |")
        self.assertEqual(out[-2], row)
        self.assertEqual(out[0], "# Builds")

    def test_a_file_without_a_table_is_refused(self):
        with self.assertRaises(ValueError):
            bv.add_row("# Builds\n\nno table here\n", "| 0.6.1 |")


class ZipNames(unittest.TestCase):
    def test_personal_and_portable_names(self):
        self.assertEqual(bv.zip_name("personal", "0.6.1", "879323cf"), "mc164-rust-personal-v0.6.1-879323cf.zip")
        self.assertEqual(bv.zip_name("portable", "0.6.1", "879323cf"), "mc164-rust-v0.6.1-879323cf.zip")
        with self.assertRaises(ValueError):
            bv.zip_name("beta", "0.6.1", "879323cf")


class RecordBuild(unittest.TestCase):
    def test_row_appended_and_patch_bumped(self):
        with tempfile.TemporaryDirectory() as d:
            vf, bf = Path(d) / "VERSION", Path(d) / "BUILDS.md"
            vf.write_text("0.6.1\n", encoding="utf-8")
            bf.write_text(BUILDS_HEAD, encoding="utf-8")
            day = datetime.date(2026, 10, 19)
            nxt = bv.record_build("0.6.1", "abcdef12", "personal", "crash fixes", date=day.isoformat(),
                                  version_file=vf, builds_file=bf)
            self.assertEqual(nxt, "0.6.2")
            self.assertEqual(vf.read_text(encoding="utf-8"), "0.6.2\n")
            self.assertIn("| 0.6.1 | 2026-10-19 | abcdef12 | personal | crash fixes |", bf.read_text(encoding="utf-8"))

    def test_a_bad_version_changes_nothing(self):
        with tempfile.TemporaryDirectory() as d:
            vf, bf = Path(d) / "VERSION", Path(d) / "BUILDS.md"
            vf.write_text("0.6\n", encoding="utf-8")
            bf.write_text(BUILDS_HEAD, encoding="utf-8")
            with self.assertRaises(ValueError):
                bv.record_build("0.6", "abcdef12", "personal", "", version_file=vf, builds_file=bf)
            self.assertEqual(bf.read_text(encoding="utf-8"), BUILDS_HEAD)

    def test_read_version_from_file(self):
        with tempfile.TemporaryDirectory() as d:
            vf = Path(d) / "VERSION"
            vf.write_text("0.6.1\n", encoding="utf-8")
            self.assertEqual(bv.read_version(vf), "0.6.1")

    def test_the_repo_files_are_valid(self):
        # the real VERSION parses and docs/BUILDS.md has its version rows
        version = bv.read_version()
        bv.parse(version)
        rows = [line for line in bv.BUILDS_FILE.read_text(encoding="utf-8").split("\n") if line.startswith("| 0.")]
        self.assertTrue(rows, "docs/BUILDS.md has no version rows")


if __name__ == "__main__":
    unittest.main()
