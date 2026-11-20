#!/usr/bin/env python3
"""Unit tests for the Rust pin (rust_pin.py): the reader of rust-toolchain.toml, the rustc -V parse and the status line
that remote.py status prints per VM. Nothing here touches a VM or rustup.

Run: python -I tools/scripts/test_rust_pin.py
"""
import os
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import rust_pin  # noqa: E402


class PinnedVersion(unittest.TestCase):
    def write(self, text):
        d = tempfile.mkdtemp()
        p = os.path.join(d, "rust-toolchain.toml")
        with open(p, "w", encoding="utf-8") as f:
            f.write(text)
        return p

    def test_repo_pin_is_an_exact_version(self):
        ver = rust_pin.pinned_version()
        self.assertRegex(ver, r"^\d+\.\d+\.\d+$")

    def test_reads_channel_with_comments(self):
        p = self.write('# comment\n[toolchain]\nchannel = "1.99.1"  # the pin\nprofile = "minimal"\n')
        self.assertEqual(rust_pin.pinned_version(p), "1.99.1")

    def test_rejects_floating_channels(self):
        for chan in ("stable", "nightly", "1.99", "beta-2026-11-01"):
            with self.subTest(chan=chan):
                p = self.write(f'[toolchain]\nchannel = "{chan}"\n')
                with self.assertRaises(ValueError):
                    rust_pin.pinned_version(p)

    def test_rejects_missing_channel(self):
        p = self.write("[toolchain]\nprofile = \"minimal\"\n")
        with self.assertRaises(ValueError):
            rust_pin.pinned_version(p)


class RustcVersion(unittest.TestCase):
    def test_parses_rustc_V_and_version_lines(self):
        self.assertEqual(rust_pin.rustc_version("rustc 1.99.1 (4a2b3c4d5 2026-10-01)\n"), "1.99.1")
        self.assertEqual(rust_pin.rustc_version("rustc 1.100.0 (abc 2026-11-01)"), "1.100.0")

    def test_no_version(self):
        self.assertIsNone(rust_pin.rustc_version(""))
        self.assertIsNone(rust_pin.rustc_version(None))
        self.assertIsNone(rust_pin.rustc_version("bash: rustc: command not found"))


class CheckLine(unittest.TestCase):
    def test_match_is_ok(self):
        line = rust_pin.check_line("civo", "rustc 1.99.1 (abc 2026-10-01)", "1.99.1")
        self.assertIn("OK", line)
        self.assertNotIn("WARNING", line)
        self.assertIn("civo", line)

    def test_mismatch_warns_with_both_versions(self):
        line = rust_pin.check_line("civo", "rustc 1.100.0 (abc 2026-11-01)", "1.99.1")
        self.assertIn("WARNING", line)
        self.assertIn("1.100.0", line)
        self.assertIn("1.99.1", line)

    def test_no_answer_warns(self):
        self.assertIn("WARNING", rust_pin.check_line("gcp", "", "1.99.1"))
        self.assertIn("WARNING", rust_pin.check_line("gcp", None, "1.99.1"))


if __name__ == "__main__":
    unittest.main(verbosity=1)
