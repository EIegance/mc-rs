"""Unit tests of update_sign.py (SRV-UPDATE): python -I tools/scripts/test_update_sign.py"""
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import update_sign as u  # noqa: E402


class SignTests(unittest.TestCase):
    def test_rfc8032_vectors(self):
        u.selftest()

    def test_keygen_refuses_to_overwrite(self):
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / "mc-rs" / "update-signing.key"
            pub = u.keygen(p)
            self.assertEqual(len(pub), 32)
            self.assertEqual(u.public_key(u.load_seed(p)), pub)
            with self.assertRaises(SystemExit):
                u.keygen(p)
            self.assertEqual(u.public_key(u.load_seed(p)), pub)

    def test_a_bundle_verifies_and_a_tampered_one_does_not(self):
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            (d / "mc-client.exe").write_bytes(b"MZ client")
            (d / "vcruntime140.dll").write_bytes(b"MZ dll")
            seed = bytes(range(32))
            out = u.build_bundle(d / "u.mcu", {"mc-client.exe": d / "mc-client.exe", "vcruntime140.dll": d / "vcruntime140.dll"},
                                 "0.7.0", "abcd1234", 3, seed)
            m, why = u.verify_bundle(out, u.public_key(seed))
            self.assertIsNone(why)
            self.assertEqual((m["version"], m["compat"], len(m["files"])), ("0.7.0", 3, 2))
            self.assertIsNone(u.verify_bundle(out, u.public_key(bytes(32)))[0], "another key")
            # rewrite the zip with one byte of a file changed
            bad = d / "bad.mcu"
            with zipfile.ZipFile(out) as src, zipfile.ZipFile(bad, "w") as dst:
                for info in src.infolist():
                    data = src.read(info.filename)
                    if info.filename == "files/mc-client.exe":
                        data = b"MZ evil!!!"
                    dst.writestr(info.filename, data)
            m, why = u.verify_bundle(bad, u.public_key(seed))
            self.assertIsNone(m)
            self.assertIn("hash", why)

    def test_no_mojang_file_gets_into_a_bundle(self):
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            for name in ("client.jar", "sounds.ogg", "../x.exe", "1.6.4.json", "mc-client.exe.bak"):
                f = d / "f"
                f.write_bytes(b"x")
                with self.assertRaises(SystemExit, msg=name):
                    u.build_bundle(d / "b.mcu", {name: f}, "0", "0", 1, bytes(32))

    def test_the_compat_line_is_found(self):
        self.assertGreaterEqual(u.read_compat(), 1)

    def test_package_bundle_skips_without_a_key_and_for_non_windows_names(self):
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            f = d / "mc-client.exe"
            f.write_bytes(b"MZ")
            old = u.key_path
            u.key_path = lambda: d / "nokey" / "update-signing.key"
            try:
                self.assertIsNone(u.package_bundle(d, "0.7.0", "abcd1234", {"mc-client.exe": f}, label="test"))
                self.assertIsNone(u.package_bundle(d, "0.7.0", "abcd1234", {"mc-client": f}, label="test"))
                u.keygen(u.key_path())
                out = u.package_bundle(d, "0.7.0", "abcd1234", {"mc-client.exe": f}, label="test")
                self.assertEqual(out.name, "update-0.7.0-abcd1234.mcu")
                self.assertIsNotNone(u.verify_bundle(out, u.public_key(u.load_seed()))[0])
            finally:
                u.key_path = old


if __name__ == "__main__":
    unittest.main()
