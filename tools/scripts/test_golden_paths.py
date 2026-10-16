#!/usr/bin/env python3
"""Unit tests for golden_paths.py (the per-worktree golden overlay: lookup order, write dir, promotion, manifest merge) and
for the VM promotion script of remote.py (run locally under bash against a temp HOME). Temp dirs only.

Run: python -I tools/scripts/test_golden_paths.py
"""
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import golden_paths as gp  # noqa: E402
import remote  # noqa: E402


def link_dir(link, target):
    """A symlink (a junction on Windows) `link` -> `target`."""
    if os.name == "nt":
        subprocess.run(["cmd", "/c", "mklink", "/J", str(link), str(target)], capture_output=True, check=True)
    else:
        Path(link).symlink_to(target)


def unlink_dir(link):
    os.rmdir(link) if os.name == "nt" else os.unlink(link)


class Tree(unittest.TestCase):
    """A fake main checkout (oracle/golden real) and a fake worktree (oracle/golden linked to it)."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        t = Path(self.tmp.name)
        self.main, self.wt = t / "main", t / "wt"
        (self.main / "oracle" / "golden").mkdir(parents=True)
        (self.wt / "oracle").mkdir(parents=True)
        link_dir(self.wt / "oracle" / "golden", self.main / "oracle" / "golden")
        self.addCleanup(unlink_dir, self.wt / "oracle" / "golden")
        self.shared = self.main / "oracle" / "golden"
        self.ov = self.wt / "oracle" / "golden-overlay"


class Resolution(Tree):
    def test_overlay_active_by_link_or_env(self):
        self.assertTrue(gp.overlay_active(self.wt, {}))
        self.assertFalse(gp.overlay_active(self.main, {}))
        self.assertFalse(gp.overlay_active(self.wt, {gp.ENV: "0"}))
        self.assertTrue(gp.overlay_active(self.main, {gp.ENV: "1"}))

    def test_write_dir(self):
        self.assertEqual(gp.write_dir(self.wt, {}), self.ov)
        self.assertEqual(gp.write_dir(self.main, {}), self.shared)
        self.assertEqual(gp.write_dir(self.wt, {gp.ENV: "0"}), self.wt / "oracle" / "golden")  # main-run VM jobs: the shared dir

    def test_read_overlay_first_then_shared(self):
        (self.shared / "a.golden").write_text("shared")
        (self.shared / "b.golden").write_text("shared")
        (self.shared / "z.golden.gz").write_bytes(b"gz")
        self.assertEqual(gp.find("a.golden", self.wt, {}), self.wt / "oracle" / "golden" / "a.golden")  # no overlay dir yet
        self.ov.mkdir()
        (self.ov / "a.golden").write_text("overlay")
        self.assertEqual(gp.find("a.golden", self.wt, {}), self.ov / "a.golden")
        self.assertEqual(gp.find("b.golden", self.wt, {}), self.wt / "oracle" / "golden" / "b.golden")
        self.assertEqual(gp.find("z.golden", self.wt, {}), self.wt / "oracle" / "golden" / "z.golden.gz")
        self.assertIsNone(gp.find("nope.golden", self.wt, {}))
        self.assertEqual(gp.find_or_shared("nope.golden", self.wt, {}), self.wt / "oracle" / "golden" / "nope.golden")
        # the main checkout never reads an overlay
        (self.main / "oracle" / "golden-overlay").mkdir()
        (self.main / "oracle" / "golden-overlay" / "a.golden").write_text("x")
        self.assertEqual(gp.find("a.golden", self.main, {}), self.shared / "a.golden")

    def test_gz_in_overlay_shadows_plain_shared_and_plain_wins_within_a_dir(self):
        (self.shared / "c.golden").write_text("shared plain")
        self.ov.mkdir()
        (self.ov / "c.golden.gz").write_bytes(b"gz")
        self.assertEqual(gp.find("c.golden", self.wt, {}), self.ov / "c.golden.gz")
        (self.ov / "c.golden").write_text("plain")
        self.assertEqual(gp.find("c.golden", self.wt, {}), self.ov / "c.golden")

    def test_directories_resolve_too(self):
        (self.shared / "screens" / "s1").mkdir(parents=True)
        self.ov.mkdir()
        (self.ov / "screens" / "s2").mkdir(parents=True)
        self.assertEqual(gp.find("screens/s2", self.wt, {}), self.ov / "screens" / "s2")
        self.assertEqual(gp.find("screens/s1", self.wt, {}), self.wt / "oracle" / "golden" / "screens" / "s1")

    def test_names_merge_both_dirs_and_both_forms(self):
        (self.shared / "a.golden").write_text("")
        (self.shared / "b.golden.gz").write_bytes(b"")
        self.ov.mkdir()
        (self.ov / "c.golden").write_text("")
        (self.ov / "a.golden.gz").write_bytes(b"")
        self.assertEqual(gp.names(self.wt, {}), ["a.golden", "b.golden", "c.golden"])


class Manifest(unittest.TestCase):
    def test_merge_replaces_adds_and_drops(self):
        with tempfile.TemporaryDirectory() as td:
            m = Path(td) / gp.MANIFEST
            m.write_bytes(b"aa  keep.golden\nbb  x.golden.gz\ncc  y.golden\n")
            gp.merge_manifest(m, {"x.golden": "11", "new.golden": "22", "y.golden": "33"}, drop=["x.golden.gz"])
            self.assertEqual(m.read_bytes(), b"aa  keep.golden\ncc  y.golden\n11  x.golden\n22  new.golden\n"
                             .replace(b"cc  y.golden", b"33  y.golden"))
            self.assertEqual(gp.read_manifest(Path(td) / "missing"), {})


class Promote(Tree):
    def test_promote_moves_files_dirs_and_merges_the_manifest(self):
        (self.shared / "keep.golden").write_bytes(b"keep\n")
        (self.shared / "old.golden").write_bytes(b"old plain")
        (self.shared / "gzd.golden.gz").write_bytes(b"old gz")
        (self.shared / "screens" / "scene").mkdir(parents=True)
        (self.shared / "screens" / "scene" / "stale.txt").write_bytes(b"stale")
        (self.shared / "screens" / "other").mkdir()
        (self.shared / "screens" / "other" / "vanilla.png").write_bytes(b"other scene")  # must survive the promotion
        gp.merge_manifest(self.shared / gp.MANIFEST, {"keep.golden": "aa", "old.golden": "bb", "gzd.golden.gz": "cc"})
        self.ov.mkdir()
        (self.ov / "old.golden").write_bytes(b"new plain")
        (self.ov / "gzd.golden").write_bytes(b"fresh plain")
        (self.ov / "screens" / "scene").mkdir(parents=True)
        (self.ov / "screens" / "scene" / "vanilla.png").write_bytes(b"png")
        (self.ov / "junk.golden.tmp").write_bytes(b"tmp")
        gp.merge_manifest(self.ov / gp.MANIFEST, {"old.golden": "b2", "gzd.golden": "c2"})
        done, total, failed = gp.promote(self.ov, self.shared)
        self.assertEqual(failed, {})
        self.assertEqual(sorted(done), ["gzd.golden", "old.golden", "screens/scene"])
        self.assertEqual(total, len(b"new plain") + len(b"fresh plain") + len(b"png"))
        self.assertEqual((self.shared / "old.golden").read_bytes(), b"new plain")
        self.assertEqual((self.shared / "gzd.golden").read_bytes(), b"fresh plain")
        self.assertFalse((self.shared / "gzd.golden.gz").exists())  # the older compressed copy is gone
        self.assertEqual((self.shared / "keep.golden").read_bytes(), b"keep\n")
        self.assertEqual(sorted(p.name for p in (self.shared / "screens" / "scene").iterdir()), ["vanilla.png"])
        self.assertEqual((self.shared / "screens" / "other" / "vanilla.png").read_bytes(), b"other scene")  # 2026-10-16 wipe
        self.assertEqual(gp.read_manifest(self.shared / gp.MANIFEST),
                         {"keep.golden": "aa", "old.golden": "b2", "gzd.golden": "c2"})
        self.assertEqual([p.name for p in self.ov.iterdir()], ["junk.golden.tmp"])  # an unfinished temp stays; no manifest left
        self.assertFalse((self.shared / "junk.golden.tmp").exists())

    def test_manifest_hash_computed_when_the_overlay_has_none(self):
        self.ov.mkdir()
        (self.ov / "h.golden").write_bytes(b"abc")
        gp.promote(self.ov, self.shared)
        self.assertEqual(gp.read_manifest(self.shared / gp.MANIFEST)["h.golden"],
                         "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
        self.assertFalse(self.ov.exists())  # emptied overlay dir removed

    def test_no_overlay_is_a_no_op_and_a_link_is_never_promoted(self):
        self.assertEqual(gp.promote(self.ov, self.shared), ([], 0, {}))
        other = Path(self.tmp.name) / "other"
        other.mkdir()
        (other / "x.golden").write_text("x")
        link_dir(self.ov, other)
        try:
            self.assertEqual(gp.promote(self.ov, self.shared), ([], 0, {}))
            self.assertTrue((other / "x.golden").exists())
        finally:
            unlink_dir(self.ov)

    def test_a_failing_move_stays_in_the_overlay(self):
        self.ov.mkdir()
        (self.ov / "a.golden").write_text("a")
        (self.ov / "b.golden").write_text("b")
        real = gp._move

        def move(src, dst):
            if Path(src).name == "a.golden":
                raise PermissionError("held open")
            real(src, dst)
        gp._move = move
        try:
            done, _, failed = gp.promote(self.ov, self.shared)
        finally:
            gp._move = real
        self.assertEqual(done, ["b.golden"])
        self.assertEqual(list(failed), ["a.golden"])
        self.assertTrue((self.ov / "a.golden").exists())
        self.assertFalse((self.shared / "a.golden").exists())

    def test_cli_prints_promoted_line(self):
        self.ov.mkdir()
        (self.ov / "a.golden").write_text("aa")
        p = subprocess.run([sys.executable, "-I", str(Path(gp.__file__)), "promote", str(self.ov), str(self.shared)],
                           capture_output=True, text=True)
        self.assertEqual(p.returncode, 0, p.stderr)
        self.assertEqual(p.stdout.strip(), "PROMOTED 1 2: a.golden")


def find_bash():
    for cand in ("C:/Program Files/Git/bin/bash.exe", "/usr/bin/bash", "/bin/bash"):
        if os.path.exists(cand):
            return cand
    return None


@unittest.skipUnless(find_bash(), "no bash")
class VmCopyLayout(unittest.TestCase):
    """The VM's promote runs a copy of golden_paths.py at /tmp/golden_paths.XXXXXX.py (one level deep): the import must not
    need the checkout root (it was an import-time IndexError), and only the explicit-path CLI / promote() are used there."""

    def test_root_is_none_for_a_shallow_copy(self):
        self.assertIsNone(gp.repo_root_of(os.path.join(os.sep, "golden_paths.XXXXXX.py")))

    def test_root_is_two_levels_above_tools_scripts(self):
        here = Path(__file__).resolve()
        self.assertEqual(gp.repo_root_of(here), here.parents[2])
        self.assertEqual(gp.ROOT, here.parents[2])

    def test_checkout_paths_refuse_without_a_root(self):
        with self.assertRaises(SystemExit):
            gp.shared_dir(None)
        with self.assertRaises(SystemExit):
            gp.overlay_dir(None)

    def test_promote_runs_from_a_shallow_copy(self):
        """The VM case: the module loaded as if it were /golden_paths.XXXXXX.py (one level deep): no import error, ROOT is
        None, and the explicit-path promote works."""
        with tempfile.TemporaryDirectory() as td:
            t = Path(td)
            src = t / "ov"
            src.mkdir()
            (src / "a.golden").write_text("a")
            g = {"__name__": "gp_shallow", "__file__": os.path.join(os.sep, "golden_paths.XXXXXX.py")}
            exec(compile(Path(gp.__file__).read_text(encoding="utf-8"), g["__file__"], "exec"), g)
            self.assertIsNone(g["ROOT"])
            self.assertEqual(g["main"](["promote", str(src), str(t / "shared")]), 0)
            self.assertEqual((t / "shared" / "a.golden").read_text(), "a")


class VmScript(unittest.TestCase):
    """remote.promote_script run by a local bash against a temp HOME (python3 is a shim for this interpreter)."""

    def test_script_promotes_skips_and_reports(self):
        with tempfile.TemporaryDirectory() as td:
            home = Path(td) / "home"
            bin_ = Path(td) / "bin"
            bin_.mkdir()
            (bin_ / "python3").write_text(f'#!/bin/sh\nexec "{Path(sys.executable).as_posix()}" "$@"\n', newline="\n")
            shared = home / remote.REPO / "oracle" / "golden"
            shared.mkdir(parents=True)
            (shared / "old.golden").write_text("old")
            ov = home / remote.REMOTE_WT / "s-agent-a" / "oracle" / "golden-overlay"
            ov.mkdir(parents=True)
            (ov / "old.golden").write_text("new")
            empty = home / remote.REMOTE_WT / "s-agent-b" / "oracle" / "golden-overlay"
            empty.mkdir(parents=True)
            script = remote.promote_script(["s-agent-a", "s-agent-b", "s-agent-missing"])
            self.assertIn("<<'GOLDEN_PATHS_PY_EOF'", script)
            env = {**os.environ, "HOME": home.as_posix(), "PATH": bin_.as_posix() + os.pathsep + os.environ["PATH"]}
            p = subprocess.run([find_bash(), "-s"], input=script.encode(), capture_output=True, env=env, timeout=120)
            out = p.stdout.decode()
            self.assertEqual(p.returncode, 0, p.stderr.decode())
            self.assertIn("s-agent-a: PROMOTED 1 3: old.golden", out)
            self.assertNotIn("s-agent-b", out)  # an empty overlay is left alone
            self.assertEqual((shared / "old.golden").read_text(), "new")
            self.assertFalse(ov.exists())

    def test_bad_names_are_refused(self):
        with self.assertRaises(ValueError):
            remote.promote_script(["s-x; rm -rf ~"])


if __name__ == "__main__":
    unittest.main()
