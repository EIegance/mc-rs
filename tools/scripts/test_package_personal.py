"""Unit tests of package_personal.py's profile and path choice (the player build is the dist profile; --fast is release):  python -I tools/scripts/test_package_personal.py"""
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import package_personal as pp  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]


class ProfileChoice(unittest.TestCase):
    def test_the_player_build_uses_the_dist_profile(self):
        self.assertEqual(pp.profile_for(False), "dist")
        self.assertEqual(pp.bin_dir(pp.profile_for(False)), ROOT / "target" / "dist")

    def test_fast_packages_the_release_profile(self):
        self.assertEqual(pp.profile_for(True), "release")
        self.assertEqual(pp.bin_dir(pp.profile_for(True)), ROOT / "target" / "release")

    def test_the_build_command_follows_the_profile_with_every_shipped_program(self):
        for profile in ("dist", "release"):
            with self.subTest(profile=profile):
                cmd = pp.build_cmd("cargo", profile)
                self.assertEqual(cmd[:4], ["cargo", "build", "--profile", profile])
                self.assertNotIn("--release", cmd)
                packages = [cmd[i + 1] for i, x in enumerate(cmd) if x == "-p"]
                self.assertEqual(packages, ["client", "launcher", "mc-server", "server-manager", "world-studio", "installer"])
                self.assertIn("mc-server/perf-layer,client/perf-layer,client/vulkan,mc-server/mimalloc,client/mimalloc", cmd)

    def test_the_side_target_dir_of_a_locked_exe_follows_the_profile(self):
        # main() looks for newer copies in target/pkg/<profile>/ (built there while the exe was locked)
        for fast, profile in ((False, "dist"), (True, "release")):
            with self.subTest(profile=profile):
                self.assertEqual(ROOT / "target" / "pkg" / pp.profile_for(fast) / "mc-client.exe",
                                 ROOT / "target" / "pkg" / profile / "mc-client.exe")


class CargoProfile(unittest.TestCase):
    def test_the_dist_profile_inherits_release_with_thin_lto_and_one_codegen_unit(self):
        try:
            import tomllib
        except ImportError:  # Python < 3.11
            self.skipTest("tomllib needs Python 3.11")
        with open(ROOT / "Cargo.toml", "rb") as f:
            prof = tomllib.load(f)["profile"]
        dist = prof["dist"]
        self.assertEqual(dist["inherits"], "release")
        self.assertEqual(dist["lto"], "thin")
        self.assertEqual(dist["codegen-units"], 1)
        self.assertEqual(prof["release"]["debug"], 1)  # crash-report debug info, inherited
        self.assertEqual(dist["package"]["launcher"]["debug"], 0)
        self.assertEqual(dist["package"]["server-manager"]["debug"], 0)
        self.assertNotIn("lto", prof["release"])  # release itself is unchanged
        self.assertNotIn("codegen-units", prof["release"])


if __name__ == "__main__":
    unittest.main()
