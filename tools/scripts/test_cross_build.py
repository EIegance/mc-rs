"""Unit tests of cross_build.py's Linux part (RM-4): python -I tools/scripts/test_cross_build.py"""
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import cross_build as cb  # noqa: E402


def bash_syntax_ok(script):
    """`bash -n` on the script (None when there is no bash)."""
    bash = shutil.which("bash")
    if bash is None:
        return None
    with tempfile.TemporaryDirectory() as d:
        f = Path(d) / "job.sh"
        f.write_text(script, encoding="utf-8", newline="\n")
        r = subprocess.run([bash, "-n", f.name], cwd=d, capture_output=True, text=True)
        return r.returncode == 0, r.stderr


class LinuxBuildTests(unittest.TestCase):
    def test_the_linux_programs_follow_the_agent_crate(self):
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            self.assertEqual(cb.linux_exes(d), ("mc_serve",), "no crates/mc-agent yet (RM-2): the server alone")
            (d / "crates" / "mc-agent").mkdir(parents=True)
            (d / "crates" / "mc-agent" / "Cargo.toml").write_text("[package]\n")
            self.assertEqual(cb.linux_exes(d), ("mc_serve", "mc-agent"))

    def test_the_cargo_arguments_build_static_musl_with_the_server_features_only(self):
        a = cb.linux_cargo_args("dist", ("mc_serve", "mc-agent"))
        self.assertEqual(a[a.index("--target") + 1], "x86_64-unknown-linux-musl")
        self.assertEqual(a[a.index("--profile") + 1], "dist")
        self.assertEqual([a[i + 1] for i, x in enumerate(a) if x == "-p"], ["mc-server", "mc-agent"])
        self.assertEqual([a[i + 1] for i, x in enumerate(a) if x == "--bin"], ["mc_serve", "mc-agent"], "not the agent's test stand-in binary")
        self.assertEqual(a[a.index("--features") + 1], "mc-server/perf-layer,mc-server/mimalloc", "the perf layer and mimalloc, nothing of the client")
        solo = cb.linux_cargo_args("release", ("mc_serve",))
        self.assertNotIn("mc-agent", solo)

    def test_the_job_script_checks_static_x86_64_and_keeps_pgo_out(self):
        body = cb.job_body("snap", "dist", False, False, linux=("mc_serve", "mc-agent"))
        self.assertIn("musl-tools", body)
        self.assertIn("CC_x86_64_unknown_linux_musl=musl-gcc", body)
        self.assertIn("-u RUSTFLAGS", body, "the Windows PGO flags do not reach the Linux build")
        self.assertIn("statically linked|static-pie linked", body)
        self.assertIn("NEEDED", body)
        self.assertTrue(body.rstrip().endswith('echo "[cross] OK"'))
        # the Windows part stays as it was (and comes first); a Linux-only job has none of it
        self.assertLess(body.index("llvm-mingw"), body.index("musl-tools"))
        only = cb.job_body("snap", "dist", False, False, linux=("mc_serve",), windows=False)
        self.assertNotIn("llvm-mingw", only)
        # a Windows-only job (the default) has no Linux part
        self.assertNotIn("musl", cb.job_body("snap", "dist", False, False))

    def test_the_generated_scripts_are_valid_bash(self):
        for kw in ({}, {"linux": ("mc_serve", "mc-agent")}, {"linux": ("mc_serve",), "windows": False}):
            r = bash_syntax_ok(cb.job_body("snap", "dist", False, True, **kw))
            if r is None:
                self.skipTest("no bash")
            self.assertTrue(r[0], f"{kw}: {r[1]}")

    def test_linux_output_goes_below_the_windows_one(self):
        self.assertEqual(cb.linux_out_dir("dist"), cb.out_dir("dist") / "linux")


if __name__ == "__main__":
    unittest.main()
