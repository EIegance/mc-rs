"""Unit tests of bgproc.py (game windows start in the background, D216):  python -I tools/scripts/test_bgproc.py"""
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bgproc  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
JAVA = ROOT / "tools" / "jdk" / "zulu8" / "bin" / ("java.exe" if os.name == "nt" else "java")


_TMP = tempfile.TemporaryDirectory()


def setUpModule():
    os.environ["MCR_PC_LOCK_DIR"] = _TMP.name  # the PC game gate (pc_gate.py) of these launches stays out of the real lock dir


def tearDownModule():
    os.environ.pop("MCR_PC_LOCK_DIR", None)
    _TMP.cleanup()


class Env(unittest.TestCase):
    def test_no_focus_is_added_to_the_environment(self):
        self.assertEqual(bgproc.background_env({"A": "1"}), {"A": "1", "MC_NO_FOCUS": "1"})

    def test_a_caller_set_value_is_kept(self):
        self.assertEqual(bgproc.background_env({"MC_NO_FOCUS": "0"})["MC_NO_FOCUS"], "0")

    def test_only_java_goes_to_the_hidden_desktop(self):
        self.assertTrue(bgproc._is_java(["C:\\jdk\\bin\\java.exe", "-cp", "x"]))
        self.assertFalse(bgproc._is_java(["target\\release\\mc-client.exe", "--jar", "x"]))

    @unittest.skipUnless(os.name == "nt", "Windows only")
    def test_show_without_activation(self):
        si = bgproc.no_activate()
        self.assertTrue(si.dwFlags & subprocess.STARTF_USESHOWWINDOW)
        self.assertEqual(si.wShowWindow, bgproc.SW_SHOWNOACTIVATE)

    def test_the_child_gets_no_focus_variable(self):
        r = bgproc.run_background([sys.executable, "-I", "-c", "import os;print(os.environ.get('MC_NO_FOCUS'))"],
                                  stdout=subprocess.PIPE, text=True)
        self.assertEqual(r.stdout.strip(), "1")


@unittest.skipUnless(os.name == "nt" and JAVA.exists(), "Windows with the project JDK only")
class Desktop(unittest.TestCase):
    def test_run_captures_output_and_exit_code(self):
        r = bgproc.run_background([str(JAVA), "-version"], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
        self.assertEqual(r.returncode, 0)
        self.assertIn("version", r.stdout)

    def test_popen_writes_to_a_file_and_waits(self):
        with tempfile.TemporaryDirectory() as d, open(Path(d) / "log.txt", "w") as lf:
            p = bgproc.popen_background([str(JAVA), "-version"], stdout=lf, stderr=subprocess.STDOUT)
            self.assertEqual(p.wait(timeout=60), 0)
            self.assertEqual(p.poll(), 0)
        self.assertTrue(p.pid > 0)

    def test_timeout_raises_like_subprocess(self):
        with self.assertRaises(subprocess.TimeoutExpired):
            bgproc.run_background([str(JAVA), "-version"], timeout=0.0001, stdout=subprocess.PIPE)


if __name__ == "__main__":
    unittest.main()
