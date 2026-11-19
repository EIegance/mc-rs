"""Unit tests of package_smoke.py's orchestration (the processes are fakes):  python -I tools/scripts/test_package_smoke.py"""
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import package_smoke as ps  # noqa: E402

OK_CLIENT = "[client] Vulkan renderer: GPU (window), 854x480\n[client] step: quit\n[render-vk] frames: 130 submitted, 0 skipped, 1 swapchains\n"
OK_SERVER = "Done. Listening on 127.0.0.1:5\nSmoke [/127.0.0.1:1] logged in with entity id 1\n"


class FakeProc:
    """A process that ended (or hangs) with a code; `on_start` writes what it would log."""
    pids = 1000

    def __init__(self, code=0, hang=False):
        FakeProc.pids += 1
        self.pid = FakeProc.pids
        self.code, self.hang, self.killed = code, hang, False
        self.returncode = None if hang else code
        self.stdin = self

    def poll(self):
        return self.returncode

    def wait(self, timeout=None):
        if self.returncode is None:
            raise subprocess.TimeoutExpired("fake", timeout)
        return self.returncode

    def kill(self):
        self.killed = True
        self.returncode = -9

    def write(self, s):
        if s == "stop\n" and not self.hang:
            self.returncode = self.code

    def flush(self):
        pass


class Rig:
    """Stands in for bgproc.popen_background: tells client and server apart by the program and writes the logs."""

    def __init__(self, work, client_log=OK_CLIENT, server_log=OK_SERVER, client_code=0, server_code=0, client_hang=False, saves=True):
        self.work, self.client_log, self.server_log = work, client_log, server_log
        self.client_code, self.server_code, self.client_hang, self.saves = client_code, server_code, client_hang, saves
        self.started = []

    def __call__(self, cmd, cwd=None, env=None, stdout=None, stderr=None, stdin=None, text=None):
        self.started.append((cmd, env))
        if "mc_serve" in cmd[0]:
            stdout.write(self.server_log)
            stdout.flush()
            return FakeProc(self.server_code)
        stdout.write(self.client_log)
        stdout.flush()
        if "--open" in cmd and self.saves:
            world = Path(cwd) / "saves" / f"Preview {ps.SEED}"
            world.mkdir(parents=True)
            (world / "level.dat").write_bytes(b"x")
        return FakeProc(self.client_code, hang=self.client_hang)


class Waiting(Rig):
    """pc_gate.popen blocks until a PC game slot is free: every start waits `delay` seconds first."""

    def __init__(self, work, delay, **kw):
        super().__init__(work, **kw)
        self.delay = delay

    def __call__(self, *a, **kw):
        time.sleep(self.delay)
        return super().__call__(*a, **kw)


class Smoke(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self.tmp.name)
        for n in ("mc-client.exe", "mc_serve.exe", "client.jar"):
            (self.dir / n).write_bytes(b"x")

    def tearDown(self):
        self.tmp.cleanup()

    def run_smoke(self, rig, **kw):
        w = self.dir / "work"
        return ps.smoke(self.dir / "mc-client.exe", self.dir / "mc_serve.exe", self.dir / "client.jar", w, popen=rig, free_port=lambda: 5, **kw)

    def test_a_clean_run_has_no_problems_and_uses_the_scripted_hooks(self):
        rig = Rig(self.dir)
        self.assertEqual(self.run_smoke(rig), [])
        (c1, env1), (srv, _), (c2, _) = rig.started
        self.assertIn("new:3:creative", c1)
        self.assertEqual(c1[c1.index("--do") + 1], ps.WORLD_STEPS)
        self.assertEqual(env1["MC_NO_FOCUS"], "1")
        self.assertNotIn("MC_VK_VALIDATION", env1)
        self.assertEqual(srv[srv.index("--host") + 1], "127.0.0.1")
        self.assertEqual(srv[srv.index("--port") + 1], "5")
        self.assertEqual(c2[c2.index("--connect") + 1], "127.0.0.1:5")

    def test_a_panic_in_the_client_log_fails(self):
        p = self.run_smoke(Rig(self.dir, client_log=OK_CLIENT + "thread 'main' panicked at x.rs:1\n"))
        self.assertTrue(any("panicked at" in x for x in p), p)

    def test_a_nonzero_exit_and_a_crash_report_fail(self):
        class Crash(Rig):
            def __call__(self, cmd, cwd=None, **kw):
                (Path(cwd) / "crash-reports").mkdir(parents=True, exist_ok=True)
                (Path(cwd) / "crash-reports" / "crash-1.txt").write_text("x")
                return super().__call__(cmd, cwd=cwd, **kw)
        p = self.run_smoke(Crash(self.dir, client_code=-1))
        self.assertTrue(any("exit code -1" in x for x in p), p)
        self.assertTrue(any("crash report" in x for x in p), p)

    def test_a_hang_is_killed_by_pid_and_reported_as_timeout(self):
        rig = Rig(self.dir, client_hang=True)
        p = self.run_smoke(rig, budget=0.3)
        self.assertEqual(len(p), 1)
        self.assertIn("timed out", p[0])

    def test_the_gate_wait_is_not_part_of_the_budget(self):
        self.assertEqual(self.run_smoke(Waiting(self.dir, delay=0.4), budget=0.3, gate_cap=5.0), [])

    def test_a_hang_after_a_gate_wait_still_times_out(self):
        p = self.run_smoke(Waiting(self.dir, delay=0.3, client_hang=True), budget=0.3, gate_cap=5.0)
        self.assertEqual(len(p), 1)
        self.assertIn("timed out", p[0])

    def test_a_gate_wait_over_the_cap_is_a_problem(self):
        p = self.run_smoke(Waiting(self.dir, delay=0.3), budget=5.0, gate_cap=0.1)
        self.assertEqual(len(p), 1)
        self.assertIn("PC game slot", p[0])

    def test_no_vulkan_line_no_quit_step_and_no_saved_world_fail(self):
        p = self.run_smoke(Rig(self.dir, client_log="[client] step: wait:120\n", saves=False))
        self.assertTrue(any("Vulkan renderer did not start" in x for x in p), p)
        self.assertTrue(any("never reached 'quit'" in x for x in p), p)
        self.assertTrue(any("level.dat" in x for x in p), p)

    def test_validation_errors_fail_only_when_asked_for(self):
        log = OK_CLIENT + "[render-vk] validation: 3 errors, 0 warnings\n"
        self.assertEqual(self.run_smoke(Rig(self.dir, client_log=log)), [])
        rig = Rig(self.dir, client_log=log)
        p = self.run_smoke(rig, validation=True)
        self.assertTrue(any("3 Vulkan validation errors" in x for x in p), p)
        self.assertEqual(rig.started[0][1]["MC_VK_VALIDATION"], "1")

    def test_a_server_that_never_listens_or_never_sees_the_login_fails(self):
        p = self.run_smoke(Rig(self.dir, server_log="starting\n", server_code=1))
        self.assertTrue(any("mc_serve" in x for x in p), p)
        p = self.run_smoke(Rig(self.dir, server_log="Done. Listening on 127.0.0.1:5\n"))
        self.assertTrue(any("never logged in" in x for x in p), p)

    def test_a_server_panic_or_exit_code_fails(self):
        p = self.run_smoke(Rig(self.dir, server_log=OK_SERVER + "panicked at y.rs:2\n", server_code=101))
        self.assertTrue(any("exit code 101" in x for x in p), p)
        self.assertTrue(any("panicked at" in x for x in p), p)

    def test_a_missing_exe_is_a_problem_not_an_exception(self):
        (self.dir / "mc_serve.exe").unlink()
        p = self.run_smoke(Rig(self.dir))
        self.assertEqual(len(p), 1)
        self.assertIn("missing", p[0])


class Wiring(unittest.TestCase):
    def test_package_personal_has_the_switches_and_runs_the_smoke_before_the_zip(self):
        text = (Path(__file__).resolve().parent / "package_personal.py").read_text(encoding="utf-8")
        self.assertIn('"--no-smoke"', text)
        self.assertIn("package_smoke.smoke(", text)
        self.assertLess(text.index("package_smoke.smoke("), text.index("zipfile.ZipFile(out"))
        self.assertNotIn("package_smoke", (Path(__file__).resolve().parent / "preland.py").read_text(encoding="utf-8"))
        self.assertNotIn("package_smoke", (Path(__file__).resolve().parent / "land.py").read_text(encoding="utf-8"))


if __name__ == "__main__":
    unittest.main()
