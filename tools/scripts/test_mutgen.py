"""Unit tests of mutgen.py (candidates located by text in HEAD, the A..B range form, unlocated candidates reported):  python -I tools/scripts/test_mutgen.py"""
import ast
import contextlib
import io
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import mutgen as mg  # noqa: E402

BASE = "pub fn base() {}\n"
F_LINES = "fn f(x: i32) -> bool {\n    x < 5\n}\n"
HEADER = "// header\n// more\n// more2\n"


def git(repo, *args):
    return subprocess.run(["git", *args], cwd=repo, capture_output=True, text=True, check=True).stdout.strip()


def commit(repo, msg):
    git(repo, "add", "-A")
    git(repo, "-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false",
        "commit", "-q", "-m", msg)
    return git(repo, "rev-parse", "HEAD")


def mutants(path):
    """The MUTS list of a generated file, as (path, old, new) tuples."""
    tree = ast.parse(Path(path).read_text(encoding="utf-8"))
    for node in tree.body:
        if isinstance(node, ast.Assign) and node.targets[0].id == "MUTS":
            return ast.literal_eval(node.value)
    raise AssertionError("no MUTS in " + str(path))


class Locate(unittest.TestCase):
    def test_unique_text_is_found_wherever_it_moved(self):
        lines = ["a", "b", "c", "    x < 5", "d"]
        self.assertEqual(mg.locate(lines, "    x < 5", 2), (3, "text"))

    def test_text_gone_is_missing(self):
        self.assertEqual(mg.locate(["a", "b"], "    x < 5", 1), (None, "missing"))

    def test_repeated_text_keeps_the_line_number_when_it_still_matches(self):
        lines = ["}", "x", "}", "y", "}"]
        self.assertEqual(mg.locate(lines, "}", 3), (2, "line"))

    def test_repeated_text_that_moved_is_ambiguous(self):
        lines = ["}", "x", "}", "y", "}"]
        self.assertEqual(mg.locate(lines, "}", 4), (None, "ambiguous"))


class Repo(unittest.TestCase):
    """A scratch git repo: c0 base, c1 adds `x < 5` in a function, c2 adds three header lines above it."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.repo = Path(self.tmp.name)
        git(self.repo, "init", "-q")
        (self.repo / "src").mkdir()
        self.file = self.repo / "src" / "lib.rs"
        self.file.write_text(BASE, encoding="utf-8")
        self.c0 = commit(self.repo, "base")
        self.file.write_text(BASE + F_LINES, encoding="utf-8")
        self.c1 = commit(self.repo, "feature")
        self.file.write_text(HEADER + BASE + F_LINES, encoding="utf-8")
        self.c2 = commit(self.repo, "header")
        self.saved_root = mg.ROOT
        mg.ROOT = self.repo

    def tearDown(self):
        mg.ROOT = self.saved_root
        self.tmp.cleanup()

    def run_mutgen(self, rev, out_name):
        out = self.repo / out_name
        buf = io.StringIO()
        with contextlib.redirect_stdout(buf):
            rc = mg.main([rev, "-o", str(out), "--path", "src/lib.rs"])
        self.assertEqual(rc, 0)
        return out, buf.getvalue()

    def test_commit_candidates_are_located_after_lines_moved(self):
        out, log = self.run_mutgen(self.c1, "m1.py")
        self.assertIn("[mutgen] 2 mutants", log)
        ms = mutants(out)
        self.assertEqual(len(ms), 2)
        current = self.file.read_text(encoding="utf-8")
        for path, old, new in ms:
            self.assertEqual(path, "src/lib.rs")
            self.assertIn(old, current)  # the snippet is in HEAD, at the moved place
            self.assertEqual(current.count(old), 1)
        self.assertEqual(sorted(new.strip() for _, _, new in ms), ["x < 6", "x <= 5"])
        self.assertNotIn("NOT LOCATED", out.read_text(encoding="utf-8"))

    def test_range_form_takes_every_commit_in_it(self):
        out, log = self.run_mutgen(f"{self.c0}..{self.c2}", "range.py")
        self.assertIn("[mutgen] 2 mutants", log)
        self.assertEqual(len(mutants(out)), 2)

    def test_candidate_whose_text_is_gone_is_reported_not_dropped(self):
        self.file.write_text(HEADER + BASE + F_LINES.replace("x < 5", "x < 7"), encoding="utf-8")
        commit(self.repo, "retune")
        out, log = self.run_mutgen(self.c1, "gone.py")
        self.assertEqual(mutants(out), [])
        self.assertIn("0 mutants", log)
        self.assertIn("1 candidates NOT LOCATED", log)
        self.assertIn("missing: src/lib.rs:", log)
        self.assertIn("# NOT LOCATED (missing) src/lib.rs:", out.read_text(encoding="utf-8"))


if __name__ == "__main__":
    unittest.main()
