#!/usr/bin/env python3
"""Unit tests for the disk guard (D1): the pure parts of remote.py (estimate table, df parsing, dir selection, refusal
message, remote listing parse) and oracle.py's drop of a matching rerun golden. Nothing here touches a VM.

Run: python -I tools/scripts/test_remote.py
"""
import doctest
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import oracle  # noqa: E402
import remote  # noqa: E402

DF = "Filesystem 1-blocks Used Available Use% Mounted on\n/dev/sda1 250000000000 240000000000 10000000000 97% /\n"


class Estimates(unittest.TestCase):
    def test_table(self):
        self.assertEqual(remote.disk_estimate_gb("mutate", 8), 120)
        self.assertEqual(remote.disk_estimate_gb("mutate", 1), 15)
        self.assertEqual(remote.disk_estimate_gb("verify"), 20)
        self.assertEqual(remote.disk_estimate_gb("test"), 10)

    def test_capture(self):
        self.assertEqual(remote.disk_estimate_gb("capture", suites=["a"]), 1)
        self.assertEqual(remote.disk_estimate_gb("capture", suites=["s"] * 39), 39)
        self.assertEqual(remote.disk_estimate_gb("capture", suites=["s"] * 40), 50)
        self.assertEqual(remote.disk_estimate_gb("capture", suites=["all"]), 50)


class Df(unittest.TestCase):
    def test_parse(self):
        self.assertEqual(remote.parse_df(DF), (250000000000, 240000000000, 10000000000))

    def test_wrapped_name(self):
        wrapped = "Filesystem 1-blocks Used Available Use% Mounted on\n/dev/mapper/a-very-long-name\n 100 60 40 60% /home\n"
        self.assertEqual(remote.parse_df(wrapped), (100, 60, 40))


def entry(name, idle, gib, in_use=False):
    return {"name": name, "idle": idle, "bytes": gib * remote.GB, "in_use": in_use}


class Deletable(unittest.TestCase):
    def test_rules(self):
        got = remote.pick_deletable([
            entry("target0", 31, 12), entry("target1", 30, 18),  # exactly 30 min is not idle for more than 30
            entry("target2", 90, 15, True),  # a process uses it
            entry("target-s-agent-ab", 121, 26), entry("target-s-agent-cd", 119, 26),
            entry("s-agent-ab", 500, 1), entry("target-verify", 9999, 36), entry("target-s-mc", 9999, 26)])
        self.assertEqual([d["name"] for d in got], ["target-s-agent-ab", "target0", "s-agent-ab"])

    def test_listing_roundtrip(self):
        free, entries = remote.parse_listing("DF /dev/sda1 250 240 10 97% /\nDIR target1 45 1048576 0\nDIR target2 99 1024 1\nnoise\n")
        self.assertEqual(free, 10)
        self.assertEqual(entries, [{"name": "target1", "idle": 45, "bytes": 1 << 30, "in_use": False},
                                   {"name": "target2", "idle": 99, "bytes": 1 << 20, "in_use": True}])
        self.assertEqual([d["name"] for d in remote.pick_deletable(entries)], ["target1"])


class Refusal(unittest.TestCase):
    def test_message(self):
        msg = remote.format_refusal("gcp", "mutate -n 8", 120, 10 * remote.GB, [entry("target1", 40, 18), entry("target0", 40, 12)])
        self.assertIn("only 10.0 GB free", msg)
        self.assertIn("mutate -n 8 needs about 120 GB", msg)
        self.assertIn("--force-disk", msg)
        self.assertLess(msg.index("target1"), msg.index("target0"))
        self.assertIn("30.0 GB in all", msg)

    def test_nothing_to_delete(self):
        self.assertIn("no idle target", remote.format_refusal("gcp", "test", 10, 0, []))


class RerunDrop(unittest.TestCase):
    def test_match_deletes_mismatch_keeps(self):
        with tempfile.TemporaryDirectory() as td:
            old = oracle.BUILD
            oracle.BUILD = Path(td)
            oracle.WORLDS.update({"worldsame": {}, "worlddiff": {}})
            try:
                rerun = Path(td) / "rerun"
                rerun.mkdir()
                for suite in ("worldsame", "worlddiff"):
                    (rerun / oracle.golden_name(suite)).write_bytes(b"x")
                oracle.drop_matching_rerun("worldsame", "aa", "aa")
                oracle.drop_matching_rerun("worlddiff", "aa", "bb")
                self.assertFalse((rerun / oracle.golden_name("worldsame")).exists())
                self.assertTrue((rerun / oracle.golden_name("worlddiff")).exists())
                oracle.drop_matching_rerun("worldsame", "aa", "aa")  # already gone: no error
            finally:
                oracle.BUILD = old
                oracle.WORLDS.pop("worldsame", None)
                oracle.WORLDS.pop("worlddiff", None)


def load_tests(loader, tests, ignore):
    tests.addTests(doctest.DocTestSuite(remote))
    return tests


if __name__ == "__main__":
    unittest.main()
