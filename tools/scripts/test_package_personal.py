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


class MissingAssets(unittest.TestCase):
    """A build without the backport files or the legacy sounds is refused (the suite update deletes what the manifest lacks)."""

    def _bp(self, d, good=True):
        import hashlib
        import json
        out = Path(d) / "bp"
        (out / "x").mkdir(parents=True)
        data = b"ogg"
        (out / "x" / "a.ogg").write_bytes(data)
        sha = hashlib.sha1(data if good else b"other").hexdigest()
        (out / "extracted.json").write_text(json.dumps({"files": [{"dest": "x/a.ogg", "sha1": sha}]}), encoding="utf-8")
        return out

    def test_complete_assets_are_no_problem(self):
        import tempfile
        with tempfile.TemporaryDirectory() as d:
            legacy = Path(d) / "legacy"
            (legacy / "sound").mkdir(parents=True)
            (legacy / "sound" / "s.ogg").write_bytes(b"x")
            problems, files = pp.asset_problems(legacy, self._bp(d))
            self.assertEqual(problems, [])
            self.assertEqual(len(files), 2)  # the file and extracted.json

    def test_a_missing_legacy_folder_or_empty_one_is_a_problem(self):
        import tempfile
        with tempfile.TemporaryDirectory() as d:
            bp = self._bp(d)
            problems, _ = pp.asset_problems(Path(d) / "nope", bp)
            self.assertTrue(any("sound files" in p for p in problems), problems)
            (Path(d) / "legacy").mkdir()
            problems, _ = pp.asset_problems(Path(d) / "legacy", bp)
            self.assertTrue(any("sound files" in p for p in problems), problems)

    def test_missing_or_changed_backport_files_are_problems(self):
        import tempfile
        with tempfile.TemporaryDirectory() as d:
            legacy = Path(d) / "legacy"
            legacy.mkdir()
            (legacy / "s.ogg").write_bytes(b"x")
            problems, _ = pp.asset_problems(legacy, Path(d) / "no-such-bp")
            self.assertTrue(any("backport assets" in p for p in problems), problems)
            problems, _ = pp.asset_problems(legacy, self._bp(d, good=False))
            self.assertTrue(any("changed since" in p for p in problems), problems)

    def test_the_linux_programs_are_packed_only_from_a_build_of_this_commit(self):
        import contextlib
        import io
        import json
        import subprocess
        import tempfile
        head = subprocess.run(["git", "rev-parse", "HEAD"], cwd=pp.ROOT, capture_output=True, text=True).stdout.strip()
        with tempfile.TemporaryDirectory() as d, contextlib.redirect_stdout(io.StringIO()) as out:
            d = Path(d)
            self.assertEqual(pp.linux_programs(False, "dist", "1.0"), ({}, None), "a local build has none")
            self.assertEqual(pp.linux_programs(True, "dist", "1.0", d), ({}, None), "no Linux build: a warning, not a failure")
            self.assertIn("WARNING", out.getvalue())
            (d / "mc_serve").write_bytes(b"\x7fELF")
            info = {"head": head, "dirty": False, "version": "1.0"}
            (d / "CROSS_BUILD.txt").write_text(json.dumps(info))
            files, refusal = pp.linux_programs(True, "dist", "1.0", d)
            self.assertEqual((files, refusal), ({"mc_serve": d / "mc_serve"}, None), "the server alone until the agent crate exists")
            (d / "mc-agent").write_bytes(b"\x7fELF")
            self.assertEqual(sorted(pp.linux_programs(True, "dist", "1.0", d)[0]), ["mc-agent", "mc_serve"])
            for bad in ({"head": "0" * 40}, {"dirty": True}, {"version": "0.9"}):
                (d / "CROSS_BUILD.txt").write_text(json.dumps({**info, **bad}))
                files, refusal = pp.linux_programs(True, "dist", "1.0", d)
                self.assertEqual(files, {})
                self.assertIn("Linux build", refusal)

    def test_main_exits_2_before_building_anything(self):
        import io
        import tempfile
        from contextlib import redirect_stderr
        from unittest import mock
        with tempfile.TemporaryDirectory() as d, mock.patch.object(pp, "GAME", Path(d)), mock.patch.object(pp.backport_assets, "packaged_files", return_value=([], ["gone"])),                 mock.patch.object(pp.cross_build, "run", side_effect=AssertionError("built before the asset check")), mock.patch.object(pp.make_studio_icon, "ensure"):
            err = io.StringIO()
            with redirect_stderr(err):
                self.assertEqual(pp.main([]), 2)
            self.assertIn("REFUSED", err.getvalue())


class LinuxServerFolder(unittest.TestCase):
    """RM-10: dist/linux-server-<version>/ and the guide files of the zip."""

    def _make(self, d, with_bundle=True):
        d = Path(d)
        agent, mcl = d / "mc-agent-1.2", d / "server-linux-1.2-abcd1234.mcl"
        agent.write_bytes(b"\x7fELF agent")
        mcl.write_bytes(b"PK mcl")
        guide = d / "LINUX-SERVER.md"
        guide.write_text("# Guide\n\n1. Step `x`\n\n<!-- TODO(coordinator): hidden -->\n", encoding="utf-8")
        return pp.linux_server_folder(d / "dist", "1.2", agent, mcl if with_bundle else None, guide)

    def test_the_folder_has_the_install_file_the_build_both_guides_and_a_five_line_readme(self):
        import tempfile
        with tempfile.TemporaryDirectory() as d:
            folder, zfiles = self._make(d)
            self.assertEqual(folder.name, "linux-server-1.2")
            self.assertEqual(sorted(p.name for p in folder.iterdir()),
                             ["LINUX-SERVER.html", "LINUX-SERVER.md", "README.txt", "mc-agent-1.2", "server-linux-1.2-abcd1234.mcl"])
            self.assertEqual((folder / "mc-agent-1.2").read_bytes(), b"\x7fELF agent")
            html = (folder / "LINUX-SERVER.html").read_text(encoding="utf-8")
            self.assertIn("<code>x</code>", html)
            self.assertNotIn("TODO", html)
            self.assertIn("TODO(coordinator)", (folder / "LINUX-SERVER.md").read_text(encoding="utf-8"), "the .md keeps the maintainer notes")
            readme = (folder / "README.txt").read_bytes().decode("utf-8")
            self.assertEqual(len(readme.strip().split("\r\n")), 5, readme)
            self.assertIn("LINUX-SERVER.html", readme)
            self.assertIn("mc-agent-1.2", readme)

    def test_the_zip_gets_the_guide_files_next_to_linux_mc_agent_without_a_second_copy_of_the_build(self):
        import tempfile
        with tempfile.TemporaryDirectory() as d:
            _, zfiles = self._make(d)
            self.assertEqual(sorted(zfiles), ["MC-RS/linux/LINUX-SERVER.html", "MC-RS/linux/LINUX-SERVER.md", "MC-RS/linux/README.txt"])
            self.assertIsInstance(zfiles["MC-RS/linux/README.txt"], bytes)
            self.assertIn(b"mc-agent (in this folder)", zfiles["MC-RS/linux/README.txt"])
            # the suite manifest accepts every one of those paths (an installed build gets them through the update)
            for a in zfiles:
                self.assertTrue(pp.update_sign.suite_valid_path(a[len("MC-RS/"):]), a)

    def test_a_rerun_replaces_the_folder_and_no_install_file_or_no_guide_makes_none(self):
        import tempfile
        with tempfile.TemporaryDirectory() as d:
            folder, _ = self._make(d)
            (folder / "stale.txt").write_text("old")
            folder, _ = self._make(d, with_bundle=False)
            self.assertFalse((folder / "stale.txt").exists())
            self.assertFalse(any(p.suffix == ".mcl" for p in folder.iterdir()))
            self.assertEqual(pp.linux_server_folder(Path(d) / "dist2", "1.2", None, None, Path(d) / "LINUX-SERVER.md"), (None, {}))
            self.assertEqual(pp.linux_server_folder(Path(d) / "dist3", "1.2", Path(d) / "mc-agent-1.2", None, Path(d) / "gone.md"), (None, {}))
            self.assertFalse((Path(d) / "dist3").exists())

    def test_the_real_guide_is_where_the_packager_looks(self):
        self.assertTrue(pp.LINUX_GUIDE_MD.is_file(), pp.LINUX_GUIDE_MD)


if __name__ == "__main__":
    unittest.main()
