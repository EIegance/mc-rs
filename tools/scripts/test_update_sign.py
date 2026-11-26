"""Unit tests of update_sign.py (SRV-UPDATE): python -I tools/scripts/test_update_sign.py"""
import contextlib
import io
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
            key = d / "nokey" / "update-signing.key"
            pubfile = d / "pub.txt"
            quiet = io.StringIO()
            with contextlib.redirect_stderr(quiet):
                out, problem = u.package_bundle(d, "0.7.0", "abcd1234", {"mc-client.exe": f}, label="test", key_file=key, pubkey_file=pubfile)
                self.assertIsNone(out)
                self.assertIn("NO UPDATE BUNDLE", problem)
                self.assertIn("NO UPDATE BUNDLE", quiet.getvalue(), "the message is loud (stderr)")
            self.assertEqual(u.package_bundle(d, "0.7.0", "abcd1234", {"mc-client": f}, label="test", key_file=key), (None, None), "not a Windows build: skipped on purpose")
            pub = u.keygen(key)
            pubfile.write_text(pub.hex() + "\n", encoding="ascii")
            out, problem = u.package_bundle(d, "0.7.0", "abcd1234", {"mc-client.exe": f}, label="test", key_file=key, pubkey_file=pubfile)
            self.assertIsNone(problem)
            self.assertEqual(out.name, "update-0.7.0-abcd1234.mcu")
            self.assertIsNotNone(u.verify_bundle(out, pub)[0])
            # a committed public key that is not this key's: the bundle is written but the packager must fail
            pubfile.write_text("00" * 32 + "\n", encoding="ascii")
            with contextlib.redirect_stderr(quiet):
                out, problem = u.package_bundle(d, "0.7.0", "abcd1234", {"mc-client.exe": f}, label="test", key_file=key, pubkey_file=pubfile)
            self.assertIsNotNone(out)
            self.assertIn("WRONG PUBLIC KEY", problem)

    def test_the_bundle_goes_inside_the_zip_where_the_server_finds_it(self):
        self.assertEqual(u.in_zip_name("0.6.23"), "updates/client-0.6.23.mcu")
        import package_friend as pf
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            bins = {}
            for name in ("mc-launcher.exe", "mc-client.exe", "mc_serve.exe"):
                (d / name).write_bytes(b"MZ fake")
                bins[name] = d / name
            key = d / "k" / "update-signing.key"
            pub = u.keygen(key)
            (d / "pub.txt").write_text(pub.hex(), encoding="ascii")
            bundle, problem = u.package_bundle(d, "0.6.23", "abcd1234", {k: v for k, v in bins.items() if k != "mc_serve.exe"}, label="t", key_file=key,
                                               pubkey_file=d / "pub.txt")
            self.assertIsNone(problem)
            out = pf.make_zip(d / "out" / "p.zip", bins, "readme", "version 0.6.23\n", bundle, "0.6.23")
            with zipfile.ZipFile(out) as z:
                self.assertIn("mc164-rust/updates/client-0.6.23.mcu", z.namelist())
                inner = d / "inner.mcu"
                inner.write_bytes(z.read("mc164-rust/updates/client-0.6.23.mcu"))
            m, why = u.verify_bundle(inner, pub)
            self.assertIsNone(why)
            self.assertEqual(sorted(e["name"] for e in m["files"]), ["mc-client.exe", "mc-launcher.exe"])
            self.assertEqual(pf.check_zip(out), [], "the friend zip stays clean with the bundle in it")


class LinuxBundleTests(unittest.TestCase):
    """RM-4: the signed Linux server build (.mcl) and the agent's one install file."""

    def files(self, d, with_agent=True):
        (d / "mc_serve").write_bytes(b"\x7fELF serve")
        out = {"mc_serve": d / "mc_serve"}
        if with_agent:
            (d / "mc-agent").write_bytes(b"\x7fELF agent bytes")
            out["mc-agent"] = d / "mc-agent"
        return out

    def test_a_linux_bundle_verifies_only_as_linux_and_holds_only_our_two_files(self):
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            seed = bytes(range(32))
            files = self.files(d)
            mcl = u.build_bundle(d / "s.mcl", files, "0.7.0", "abcd1234", 3, seed, u.PLATFORM_LINUX)
            m, why = u.verify_bundle(mcl, u.public_key(seed), u.PLATFORM_LINUX)
            self.assertIsNone(why)
            self.assertEqual((m["platform"], sorted(e["name"] for e in m["files"])), ("linux-x86_64", ["mc-agent", "mc_serve"]))
            m, why = u.verify_bundle(mcl, u.public_key(seed))
            self.assertIsNone(m)
            self.assertIn("linux-x86_64", why, "the Windows reader refuses a linux bundle")
            # a Windows bundle has no platform field and is no linux bundle
            (d / "mc-client.exe").write_bytes(b"MZ")
            mcu = u.build_bundle(d / "u.mcu", {"mc-client.exe": d / "mc-client.exe"}, "0.7.0", "abcd1234", 3, seed)
            with zipfile.ZipFile(mcu) as z:
                self.assertNotIn("platform", z.read("manifest.json").decode())
            self.assertIsNone(u.verify_bundle(mcu, u.public_key(seed), u.PLATFORM_LINUX)[0])
            for name in ("mc-client.exe", "client.jar", "sh", "mc_serve.exe", "../mc_serve"):
                with self.assertRaises(SystemExit, msg=name):
                    u.build_bundle(d / "bad.mcl", {name: d / "mc_serve"}, "0", "0", 1, seed, u.PLATFORM_LINUX)
            with self.assertRaises(SystemExit):
                u.build_bundle(d / "bad.mcu", {"mc_serve": d / "mc_serve"}, "0", "0", 1, seed)

    def test_the_one_file_is_the_agent_then_the_bundle_then_the_trailer(self):
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            seed = bytes(range(32))
            files = self.files(d)
            mcl = u.build_bundle(d / "s.mcl", files, "0.7.0", "abcd1234", 3, seed, u.PLATFORM_LINUX)
            one = u.write_agent_file(d / "mc-agent-0.7.0", files["mc-agent"], mcl)
            data = one.read_bytes()
            agent = files["mc-agent"].read_bytes()
            self.assertTrue(data.startswith(agent))
            self.assertEqual(data[-8:], b"MCRSAGT1")
            self.assertEqual(int.from_bytes(data[-16:-8], "little"), len(agent))
            self.assertEqual(u.read_agent_file(one), mcl.read_bytes())
            self.assertIsNone(u.read_agent_file(files["mc-agent"]), "a plain binary carries no bundle")
            # the appended bundle is a real zip the verifier reads
            inner = d / "inner.mcl"
            inner.write_bytes(u.read_agent_file(one))
            self.assertIsNone(u.verify_bundle(inner, u.public_key(seed), u.PLATFORM_LINUX)[1])

    def test_package_linux_skips_loudly_without_a_key_and_writes_both_files_with_one(self):
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            files = self.files(d)
            key = d / "k" / "update-signing.key"
            pubfile = d / "pub.txt"
            quiet = io.StringIO()
            with contextlib.redirect_stderr(quiet):
                mcl, one, problem = u.package_linux(d / "dist", "0.7.0", "abcd1234", files, label="test", key_file=key, pubkey_file=pubfile)
            self.assertEqual((mcl, one), (None, None))
            self.assertIn("NO LINUX BUNDLE", problem)
            self.assertIn("NO LINUX BUNDLE", quiet.getvalue())
            self.assertFalse((d / "dist").exists())
            pub = u.keygen(key)
            pubfile.write_text(pub.hex() + "\n", encoding="ascii")
            mcl, one, problem = u.package_linux(d / "dist", "0.7.0", "abcd1234", files, label="test", key_file=key, pubkey_file=pubfile)
            self.assertIsNone(problem)
            self.assertEqual((mcl.name, one.name), ("server-linux-0.7.0-abcd1234.mcl", "mc-agent-0.7.0"))
            self.assertIsNone(u.verify_bundle(mcl, pub, u.PLATFORM_LINUX)[1])
            self.assertEqual(u.read_agent_file(one), mcl.read_bytes())
            # no agent binary yet (RM-2 not built): the server build alone, no one-file
            mcl, one, problem = u.package_linux(d / "dist2", "0.7.0", "abcd1234", self.files(d, with_agent=False), label="test", key_file=key, pubkey_file=pubfile)
            self.assertIsNone(one)
            self.assertEqual([e["name"] for e in u.verify_bundle(mcl, pub, u.PLATFORM_LINUX)[0]["files"]], ["mc_serve"])
            self.assertEqual(list((d / "dist2").iterdir()), [mcl])
            # a committed public key that is not this key's: written, but the packager must fail
            pubfile.write_text("00" * 32 + "\n", encoding="ascii")
            with contextlib.redirect_stderr(quiet):
                mcl, one, problem = u.package_linux(d / "dist3", "0.7.0", "abcd1234", files, label="test", key_file=key, pubkey_file=pubfile)
            self.assertIsNotNone(mcl)
            self.assertIn("WRONG PUBLIC KEY", problem)

    def test_the_committed_testdata_is_what_the_rust_tests_read(self):
        """crates/mc-update/testdata/python-made.mcl + python-made-agent (seed bytes 0..32) verify here too, so both sides agree on the format."""
        td = Path(__file__).resolve().parents[2] / "crates" / "mc-update" / "testdata"
        pub = u.public_key(bytes(range(32)))
        m, why = u.verify_bundle(td / "python-made.mcl", pub, u.PLATFORM_LINUX)
        self.assertIsNone(why)
        self.assertEqual((m["version"], m["compat"]), ("0.7.0", 4))
        self.assertEqual(u.read_agent_file(td / "python-made-agent"), (td / "python-made.mcl").read_bytes())

    def test_the_suite_carries_the_one_file_as_linux_mc_agent(self):
        # package_personal puts it at MC-RS/linux/mc-agent: a valid suite path, so every install (and the build host's /mc-agent) gets it
        self.assertTrue(u.suite_valid_path("linux/mc-agent"))
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            z = d / "p.zip"
            with zipfile.ZipFile(z, "w") as f:
                f.writestr("MC-RS/mc-client.exe", b"client")
                f.writestr("MC-RS/linux/mc-agent", b"one file")
            self.assertEqual([r for r, _ in u.suite_members(z)], ["linux/mc-agent", "mc-client.exe"])


class SuiteTests(unittest.TestCase):
    """INST-1: dist/suite-<version>-<commit8>/ from a (fake) personal zip."""

    def fake_zip(self, d):
        z = d / "p.zip"
        with zipfile.ZipFile(z, "w") as f:
            f.writestr("MC-RS/mc-client.exe", b"client")
            f.writestr("MC-RS/mc-launcher.exe", b"launcher")
            f.writestr("MC-RS/vendor-private/1.6.4/client.jar", b"jar")
            f.writestr("MC-RS/vendor-private/backports/same.ogg", b"jar")  # same content, two paths: one blob
            f.writestr("MC-RS/README.txt", b"readme")
            f.writestr("MC-RS/VERSION", b"version 1")
            f.writestr("MC-RS/run/launcher.json", b"{}")
            f.writestr("MC-RS/updates/client-0.7.0.mcu", b"mcu")
            f.writestr("MC-RS/updates/notes.txt", b"not a bundle")
            f.writestr("MC-RS/updates/sub/x.mcu", b"nested")
            f.writestr("MC-RS/data/saves/x", b"precious")
            f.writestr("OTHER/ignored.txt", b"x")
        return z

    def test_the_suite_folder_is_signed_complete_and_has_no_user_data(self):
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            key = d / "k" / "update-signing.key"
            pub = u.keygen(key)
            (d / "pub.txt").write_text(pub.hex(), encoding="ascii")
            z = self.fake_zip(d)
            out, problem = u.package_suite(d / "dist", z, "0.7.0", "abcd1234", notes="what is new", label="t", key_file=key, pubkey_file=d / "pub.txt")
            self.assertIsNone(problem)
            self.assertEqual(out.name, "suite-0.7.0-abcd1234")
            m, why = u.verify_suite(out, pub)
            self.assertIsNone(why)
            self.assertEqual((m["format"], m["name"], m["version"], m["commit"], m["notes"]), (1, "Minecraft 1.6.4 RS", "0.7.0", "abcd1234", "what is new"))
            self.assertEqual(m["compat"], u.read_compat())
            self.assertTrue(m["created"].endswith("Z"))
            self.assertEqual([e["path"] for e in m["files"]],
                             ["README.txt", "VERSION", "mc-client.exe", "mc-launcher.exe", "updates/client-0.7.0.mcu", "vendor-private/1.6.4/client.jar", "vendor-private/backports/same.ogg"])
            self.assertEqual(len(list((out / "files").iterdir())), 6, "content-addressed: equal files share a blob")
            self.assertFalse(any(e["path"].split("/")[0] in ("data", "run", "game", "servers") for e in m["files"]))
            self.assertEqual([e["path"] for e in m["files"] if e["path"].startswith("updates/")], ["updates/client-0.7.0.mcu"], "only the signed client bundle of updates/")
            self.assertIsNone(u.verify_suite(out, u.public_key(bytes(32)))[0], "another key")
            # a tampered blob and a tampered manifest are caught
            blob = out / "files" / m["files"][2]["sha256"]
            blob.write_bytes(b"evil")
            self.assertIn("hash", u.verify_suite(out, pub)[1])
            blob.write_bytes(b"client")
            self.assertIsNone(u.verify_suite(out, pub)[1])
            (out / "manifest.json").write_bytes((out / "manifest.json").read_bytes().replace(b"0.7.0", b"9.9.9"))
            self.assertIn("signature", u.verify_suite(out, pub)[1])

    def test_the_sequence_only_grows_and_the_setup_hash_is_signed(self):
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            self.assertEqual(u.next_sequence(d, now=1000), 1000)
            self.assertEqual(u.next_sequence(d, now=1000), 1001, "same second: still bigger")
            self.assertEqual(u.next_sequence(d, now=500), 1002, "a clock that went back never lowers it")
            self.assertEqual(u.next_sequence(d, now=5000), 5000)
            (d / u.SEQUENCE_FILE).write_text("garbage", encoding="ascii")
            self.assertEqual(u.next_sequence(d, now=7), 7, "a broken state file restarts from the clock")
            key = d / "k" / "update-signing.key"
            pub = u.keygen(key)
            (d / "pub.txt").write_text(pub.hex(), encoding="ascii")
            z = self.fake_zip(d)
            setup = d / "mc-installer.exe"
            setup.write_bytes(b"MZ web setup")
            out1, problem = u.package_suite(d / "dist", z, "0.7.0", "abcd1234", label="t", key_file=key, pubkey_file=d / "pub.txt", setup_exe=setup)
            self.assertIsNone(problem)
            m1, why = u.verify_suite(out1, pub)
            self.assertIsNone(why)
            self.assertEqual(m1["setup_sha256"], __import__("hashlib").sha256(b"MZ web setup").hexdigest())
            out2, _ = u.package_suite(d / "dist2", z, "0.7.1", "abcd1235", label="t", key_file=key, pubkey_file=d / "pub.txt")
            m2, _ = u.verify_suite(out2, pub)
            self.assertGreater(m2["sequence"], m1["sequence"], "each build gets a bigger sequence")
            self.assertNotIn("setup_sha256", m2, "no setup given: none named")

    def test_no_key_skips_with_the_same_warning_and_a_wrong_public_key_is_flagged(self):
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            z = self.fake_zip(d)
            with contextlib.redirect_stderr(io.StringIO()):
                out, problem = u.package_suite(d / "dist", z, "0.7.0", "abcd1234", label="t", key_file=d / "none.key", pubkey_file=d / "pub.txt")
            self.assertIsNone(out)
            self.assertIn("no update signing key", problem)
            self.assertFalse((d / "dist").exists())
            key = d / "k" / "update-signing.key"
            u.keygen(key)
            (d / "pub.txt").write_text("00" * 32, encoding="ascii")
            with contextlib.redirect_stderr(io.StringIO()):
                out, problem = u.package_suite(d / "dist", z, "0.7.0", "abcd1234", label="t", key_file=key, pubkey_file=d / "pub.txt")
            self.assertIn("WRONG PUBLIC KEY", problem)

    def test_paths_mirror_the_rust_rules(self):
        for bad in ["data/x", "Data", "../x", "a/../x", "/abs", "C:/x", "a\b", "", "a//b", ".staging/x", "x.", "suite-installed.json", "install-info.json", "Install-Info.json", "uninstall.exe", "UNINSTALL.EXE"]:
            self.assertFalse(u.suite_valid_path(bad), bad)
        for ok in ["mc-client.exe", "vendor-private/1.6.4/client.jar", "database/x", "tools/uninstall.exe", "sub/install-info.json"]:
            self.assertTrue(u.suite_valid_path(ok), ok)
        with tempfile.TemporaryDirectory() as d:
            z = Path(d) / "bad.zip"
            with zipfile.ZipFile(z, "w") as f:
                f.writestr("MC-RS/a/../evil.exe", b"x")
            with self.assertRaises(SystemExit):
                u.suite_members(z)

    def test_a_rebuilt_folder_replaces_the_old_one(self):
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            z = self.fake_zip(d)
            seed = bytes(range(32))
            u.build_suite(d / "s", z, "1", "c", 3, seed)
            (d / "s" / "stale").write_text("x")
            u.build_suite(d / "s", z, "1", "c", 3, seed)
            self.assertFalse((d / "s" / "stale").exists())
            self.assertFalse((d / "s.tmp").exists())


if __name__ == "__main__":
    unittest.main()
