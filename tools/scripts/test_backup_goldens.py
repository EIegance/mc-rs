#!/usr/bin/env python3
"""Unit tests for backup_goldens.py (temp dirs only; never touches the real goldens or D:).

Run: python -I tools/scripts/test_backup_goldens.py
"""
import gzip
import io
import os
import sys
import tarfile
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import backup_goldens as bg  # noqa: E402


def write(path, data, mtime=None):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data)
    if mtime is not None:
        os.utime(path, (mtime, mtime))


class ListingTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name) / "golden"
        self.root.mkdir()

    def tearDown(self):
        self.tmp.cleanup()

    def test_gzip_trailer_gives_logical_size_and_tmp_is_skipped(self):
        write(self.root / "a.golden.gz", gzip.compress(b"x" * 1000))
        write(self.root / "b.golden", b"yy")
        write(self.root / "c.golden.gz.tmp", b"partial")
        got = {e["raw"]: e for e in bg.listing(self.root)}
        self.assertEqual(sorted(got), ["a.golden.gz", "b.golden"])
        self.assertEqual(got["a.golden.gz"]["name"], "a.golden")
        self.assertEqual(got["a.golden.gz"]["size"], 1000)
        self.assertEqual(got["b.golden"]["size"], 2)

    def test_symlinked_directory_is_not_followed(self):
        outside = Path(self.tmp.name) / "outside"
        write(outside / "secret.golden", b"no")
        try:
            os.symlink(outside, self.root / "link", target_is_directory=True)
        except (OSError, NotImplementedError):
            self.skipTest("symlinks need privilege on this machine")
        self.assertEqual([e["raw"] for e in bg.listing(self.root)], [])

    @unittest.skipUnless(os.name == "nt", "junctions are Windows only")
    def test_junction_is_not_followed(self):
        import subprocess
        outside = Path(self.tmp.name) / "outside"
        write(outside / "secret.golden", b"no")
        link = self.root / "junction"
        r = subprocess.run(["cmd", "/c", "mklink", "/J", str(link), str(outside)], capture_output=True)
        if r.returncode != 0:
            self.skipTest("cannot create a junction here")
        try:
            self.assertEqual([e["raw"] for e in bg.listing(self.root)], [])
            self.assertTrue((outside / "secret.golden").is_file())  # the target is untouched
        finally:
            os.rmdir(link)  # removes the junction only, before the temp dir is cleaned up


class MirrorTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        base = Path(self.tmp.name)
        self.golden = base / "golden"
        self.dest = base / "backup"
        write(self.golden / "plain.golden", b"alpha\n" * 50, mtime=1_700_000_000)
        write(self.golden / "blocks.golden", b"direct\n", mtime=1_700_000_000)  # golden_gz.DIRECT: stays plain
        write(self.golden / "old.golden.gz", gzip.compress(b"already\n"), mtime=1_700_000_000)
        write(self.golden / "screens" / "shot.png", b"\x89PNG-ish", mtime=1_700_000_000)

    def tearDown(self):
        self.tmp.cleanup()

    def run_main(self, *extra):
        return bg.main(["--golden", str(self.golden), "--dest", str(self.dest), *extra])

    def test_mirror_stores_and_manifests_then_is_idempotent(self):
        self.assertEqual(self.run_main(), 0)
        self.assertEqual(gzip.decompress((self.dest / "plain.golden.gz").read_bytes()), b"alpha\n" * 50)
        self.assertTrue((self.dest / "blocks.golden").is_file())
        self.assertTrue((self.dest / "old.golden.gz").is_file())
        self.assertTrue((self.dest / "screens" / "shot.png").is_file())
        man = bg.read_manifest(self.dest)
        self.assertEqual(man["plain.golden"]["mode"], "gzip")
        self.assertEqual(man["plain.golden"]["stored"], "plain.golden.gz")
        self.assertEqual(man["blocks.golden"]["mode"], "copy")
        self.assertEqual(man["plain.golden"]["sha256"], bg.sha256_file(self.golden / "plain.golden"))
        to_copy, unchanged = bg.plan_mirror(self.golden, self.dest, 0.0)
        self.assertEqual(to_copy, [])
        self.assertEqual(len(unchanged), 4)

    def test_changed_file_is_the_only_one_recopied(self):
        self.run_main()
        write(self.golden / "plain.golden", b"beta, longer now\n" * 9, mtime=1_700_000_500)
        to_copy, unchanged = bg.plan_mirror(self.golden, self.dest, 0.0)
        self.assertEqual([e["raw"] for e, _, _ in to_copy], ["plain.golden"])
        self.run_main()
        man = bg.read_manifest(self.dest)
        self.assertEqual(man["plain.golden"]["size"], len(b"beta, longer now\n" * 9))
        self.assertEqual(gzip.decompress((self.dest / "plain.golden.gz").read_bytes()), b"beta, longer now\n" * 9)

    def test_dry_run_writes_nothing(self):
        self.run_main("--dry-run")
        self.assertFalse(self.dest.exists())

    def test_restore_roundtrip_refuses_newer_and_force_overwrites(self):
        self.run_main()
        target = Path(self.tmp.name) / "restored"
        self.assertEqual(bg.main(["--restore", "--golden", str(target), "--dest", str(self.dest)]), 0)
        self.assertEqual((target / "plain.golden").read_bytes(), b"alpha\n" * 50)
        self.assertEqual(int((target / "plain.golden").stat().st_mtime), 1_700_000_000)
        self.assertEqual(bg.main(["--restore", "--golden", str(target), "--dest", str(self.dest)]), 0)  # identical

        write(target / "plain.golden", b"local edit", mtime=1_800_000_000)  # newer than the backup
        self.assertEqual(bg.main(["--restore", "--golden", str(target), "--dest", str(self.dest)]), 1)
        self.assertEqual((target / "plain.golden").read_bytes(), b"local edit")
        self.assertEqual(bg.main(["--restore", "--golden", str(target), "--dest", str(self.dest), "--force"]), 0)
        self.assertEqual((target / "plain.golden").read_bytes(), b"alpha\n" * 50)

    def test_restore_detects_a_corrupt_backup(self):
        self.run_main()
        (self.dest / "blocks.golden").write_bytes(b"rotten")
        target = Path(self.tmp.name) / "restored"
        self.assertEqual(bg.main(["--restore", "--golden", str(target), "--dest", str(self.dest)]), 1)
        self.assertFalse((target / "blocks.golden").exists())


class HelperTests(unittest.TestCase):
    def test_unsafe_manifest_names_are_refused(self):
        for bad in ["../x.golden", "/abs.golden", "a/../../b", "c\\d.golden", "", "./x"]:
            with self.assertRaises(ValueError, msg=bad):
                bg.safe_rel(bad)
        self.assertEqual(bg.safe_rel("screens/a.png"), Path("screens", "a.png"))

    def test_manifest_round_trip(self):
        with tempfile.TemporaryDirectory() as d:
            dest = Path(d)
            entries = {"a/b.golden": {"name": "a/b.golden", "stored": "a/b.golden.gz", "mode": "gzip", "size": 7,
                                      "mtime": 12, "sha256": "ab" * 32}}
            bg.write_manifest(dest, entries)
            self.assertEqual(bg.read_manifest(dest), entries)

    def test_differing_uses_name_and_size(self):
        remote = [{"raw": "a.golden.gz", "name": "a.golden", "size": 10, "rawsize": 30},
                  {"raw": "b.golden", "name": "b.golden", "size": 5, "rawsize": 5},
                  {"raw": "c.golden", "name": "c.golden", "size": 9, "rawsize": 9}]
        local = [{"raw": "a.golden", "name": "a.golden", "size": 10},
                 {"raw": "b.golden", "name": "b.golden", "size": 6}]
        self.assertEqual([e["raw"] for e in bg.differing(remote, local)], ["b.golden", "c.golden"])

    def test_pull_from_stream_takes_only_wanted_and_matching_members(self):
        buf = io.BytesIO()
        with tarfile.open(fileobj=buf, mode="w") as tf:
            for name, data in [("a.golden", b"aaaa"), ("sub/b.golden", b"bbbbbb"), ("unexpected", b"u")]:
                info = tarfile.TarInfo(name)
                info.size = len(data)
                info.mtime = 1234
                tf.addfile(info, io.BytesIO(data))
        buf.seek(0)
        with tempfile.TemporaryDirectory() as d:
            got = bg.pull_from_stream(buf, {"a.golden": 4, "sub/b.golden": 99}, Path(d))
            self.assertEqual(sorted(got), ["a.golden"])
            self.assertEqual((Path(d) / "a.golden").read_bytes(), b"aaaa")
            self.assertFalse((Path(d) / "sub" / "b.golden").exists())
            self.assertFalse((Path(d) / "unexpected").exists())
            self.assertEqual(got["a.golden"]["sha256"], bg.sha256_file(Path(d) / "a.golden"))
            self.assertEqual(got["a.golden"]["mtime"], 1234)


if __name__ == "__main__":
    unittest.main()
