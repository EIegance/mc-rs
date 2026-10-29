"""Unit tests of package_friend.py's forbidden-file check:  python -I tools/scripts/test_package_friend.py"""
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import package_friend as pf  # noqa: E402


class ForbiddenEntries(unittest.TestCase):
    CLEAN = ["mc164-rust/mc-launcher.exe", "mc164-rust/mc-client.exe", "mc164-rust/mc_serve.exe",
             "mc164-rust/README.txt", "mc164-rust/VERSION"]

    def test_the_normal_package_is_clean(self):
        self.assertEqual(pf.forbidden_entries(self.CLEAN), [])

    def test_mojang_folders_are_caught(self):
        for name in ["mc164-rust/vendor-private/1.6.4/1.6.4.json", "vendor-private/readme.txt",
                     "mc164-rust/reference/src/client/Foo.java", "oracle/golden/world.bin", "mc164-rust/golden/x.txt",
                     "mc164-rust/assets/virtual/legacy/sound/a.txt", "assets/", "x/natives/lwjgl64.dll",
                     "x/libraries/org/lwjgl/a.txt", "x/.minecraft/options.txt", "x/oracle/suites/a.json"]:
            with self.subTest(name=name):
                self.assertEqual(len(pf.forbidden_entries([name])), 1, name)

    def test_forbidden_file_types_are_caught(self):
        for name in ["mc164-rust/client.jar", "mc164-rust/minecraft.JAR", "a/b/Block.class", "sound/step.ogg",
                     "screenshots/2026-10-14.png", "shot.PNG", "r.0.0.mca", "level.dat", "en_US.lang", "pack.mcmeta",
                     "mc164-rust/inner.zip", "x/1.6.4.json"]:
            with self.subTest(name=name):
                self.assertEqual(len(pf.forbidden_entries([name])), 1, name)

    def test_the_backport_assets_never_reach_a_friend_package(self):
        # vendor-private/backports/ holds Mojang's textures and sounds (BP-0): only package_personal.py ships them
        for name in ["mc164-rust/vendor-private/backports/extracted.json", "vendor-private/backports/textures/blocks/bp_glass_red.png",
                     "mc164-rust/vendor-private/backports/sound/mob/witch/idle1.ogg", "mc164-rust/vendor-private/mc-jars/1.21.7/1.21.7.jar",
                     "mc164-rust/textures/blocks/bp_glass_red.png", "mc164-rust/sound/bp/enderchest/open.ogg"]:
            with self.subTest(name=name):
                self.assertEqual(len(pf.forbidden_entries([name])), 1, name)

    def test_backslashes_and_case_do_not_hide_anything(self):
        self.assertEqual(len(pf.forbidden_entries(["mc164-rust\\Vendor-Private\\x.txt"])), 1)
        self.assertEqual(len(pf.forbidden_entries(["mc164-rust\\ASSETS\\x.txt"])), 1)

    def test_similar_names_are_not_false_positives(self):
        self.assertEqual(pf.forbidden_entries(["mc164-rust/assets.txt", "mc164-rust/jarvis.exe", "mc164-rust/runner.exe"]), [])

    def test_every_bad_entry_is_reported(self):
        bad = pf.forbidden_entries(self.CLEAN + ["a.jar", "assets/x", "ok.txt"])
        self.assertEqual([n for n, _ in bad], ["a.jar", "assets/x"])


class MakeZip(unittest.TestCase):
    def test_clean_zip_is_written_and_checked(self):
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            bins = {}
            for name in ("mc-launcher.exe", "mc-client.exe", "mc_serve.exe"):
                (d / name).write_bytes(b"MZ fake")
                bins[name] = d / name
            out = pf.make_zip(d / "out" / "p.zip", bins, "readme\n", "commit abc\n")
            with zipfile.ZipFile(out) as z:
                self.assertEqual(sorted(z.namelist()), sorted(f"mc164-rust/{n}" for n in
                                                              ["mc-launcher.exe", "mc-client.exe", "mc_serve.exe", "README.txt", "VERSION"]))
            self.assertEqual(pf.check_zip(out), [])

    def test_a_forbidden_file_fails_the_packaging_and_leaves_no_zip(self):
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            (d / "client.jar").write_bytes(b"PK fake")
            with self.assertRaises(SystemExit) as e:
                pf.make_zip(d / "p.zip", {"client.jar": d / "client.jar"}, "readme", "v")
            self.assertIn("REFUSED", str(e.exception))
            self.assertFalse((d / "p.zip").exists())
            self.assertFalse((d / "p.zip.tmp").exists())

    def test_check_zip_reads_an_existing_archive(self):
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / "x.zip"
            with zipfile.ZipFile(p, "w") as z:
                z.writestr("mc164-rust/README.txt", "ok")
                z.writestr("mc164-rust/assets/minecraft/textures/blocks/stone.png", "x")
            self.assertEqual(len(pf.check_zip(p)), 1)


if __name__ == "__main__":
    unittest.main()
