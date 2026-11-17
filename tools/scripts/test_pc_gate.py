"""Unit tests of pc_gate.py (the PC game gate: one session at a time, below-normal priority, half the cores):
python -I tools/scripts/test_pc_gate.py"""
import os
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path
from unittest import mock

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import bgproc  # noqa: E402
import pc_gate  # noqa: E402

CHILD = """
import sys, time
sys.path.insert(0, {scripts!r})
import pc_gate
try:
    pc_gate.acquire({label!r}, timeout={timeout}, poll=0.05)
except TimeoutError:
    print('timeout', flush=True); sys.exit(3)
print('got', time.time(), flush=True)
time.sleep({hold})
pc_gate.release()
print('done', time.time(), flush=True)
"""


class GateCase(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        env = {"MCR_PC_LOCK_DIR": self.tmp.name, "MCR_PC_GATE": "1", "MCR_PC_GAME_SLOTS": "1", "MCR_PC_STALE_SECS": "600"}
        p = mock.patch.dict(os.environ, env)
        p.start()
        self.addCleanup(p.stop)
        os.environ.pop(pc_gate.HOLDER_ENV, None)
        pc_gate._S.count = 0
        self.addCleanup(self._drain)

    def _drain(self):
        pc_gate._S.count = min(pc_gate._S.count, 1)
        pc_gate.release()
        pc_gate._S.count = 0

    def child(self, label="child", timeout=30, hold=0.0, inherit=False):
        env = dict(os.environ)
        if not inherit:
            env.pop(pc_gate.HOLDER_ENV, None)
        code = CHILD.format(scripts=str(HERE), label=label, timeout=timeout, hold=hold)
        return subprocess.Popen([sys.executable, "-I", "-c", code], stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, env=env)

    def lock_file(self):
        return Path(self.tmp.name) / "pc-game.lock"


class Cpu(unittest.TestCase):
    def test_half_of_sixteen_cores_is_the_top_eight(self):
        self.assertEqual(pc_gate.cpu_mask(0xFFFF, 0.5), 0xFF00)

    def test_a_sparse_allowed_mask_keeps_the_highest_allowed_cores(self):
        self.assertEqual(pc_gate.cpu_mask(0b10101010, 0.5), 0b10100000)

    def test_at_least_one_core(self):
        self.assertEqual(pc_gate.cpu_mask(0xFF, 0.01), 0x80)

    def test_a_single_core_or_all_cores_needs_no_mask(self):
        self.assertIsNone(pc_gate.cpu_mask(1, 0.5))
        self.assertIsNone(pc_gate.cpu_mask(0xFF, 1.0))
        self.assertIsNone(pc_gate.cpu_mask(0, 0.5))

    def test_odd_core_counts_round(self):
        self.assertEqual(bin(pc_gate.cpu_mask(0x1FF, 0.5)).count("1"), 4)  # round(4.5) = 4 (banker's); never zero, never all

    def test_policy_reads_the_environment(self):
        with mock.patch.dict(os.environ, {"MCR_PC_GATE": "1"}), mock.patch.object(pc_gate, "_allowed_mask", return_value=0xFFFF):
            os.environ.pop("MCR_PC_FULL_CPU", None)
            os.environ.pop("MCR_PC_CPU_FRACTION", None)
            self.assertEqual(pc_gate.policy().mask, 0xFF00)
            os.environ["MCR_PC_CPU_FRACTION"] = "0.25"
            self.assertEqual(pc_gate.policy().mask, 0xF000)
            os.environ["MCR_PC_CPU_FRACTION"] = "banana"  # invalid: the default
            self.assertEqual(pc_gate.policy().mask, 0xFF00)
            os.environ["MCR_PC_FULL_CPU"] = "1"
            pol = pc_gate.policy()
            self.assertTrue(pol.on)
            self.assertIsNone(pol.mask)
            self.assertIn("MCR_PC_FULL_CPU", pol.describe())

    def test_gate_off(self):
        with mock.patch.dict(os.environ, {"MCR_PC_GATE": "0"}):
            self.assertFalse(pc_gate.enabled())
            self.assertFalse(pc_gate.policy().on)
            self.assertEqual(pc_gate.creation_flags(5), 5)


class Priority(unittest.TestCase):
    def setUp(self):
        p = mock.patch.dict(os.environ, {"MCR_PC_GATE": "1", "MCR_PC_CPU_FRACTION": "0.5"})
        p.start()
        self.addCleanup(p.stop)
        os.environ.pop("MCR_PC_FULL_CPU", None)
        q = mock.patch.object(pc_gate, "_allowed_mask", return_value=0xFFFF)
        q.start()
        self.addCleanup(q.stop)

    def test_applies_below_normal_and_the_mask_to_an_own_process(self):
        pc_gate.register_own(424242)
        with mock.patch.object(pc_gate, "_set_priority_and_affinity") as m:
            self.assertTrue(pc_gate.apply(424242, name="mc-client.exe"))
        m.assert_called_once_with(424242, pc_gate.BELOW_NORMAL, 0xFF00)

    def test_full_cpu_keeps_the_priority_but_no_mask(self):
        pc_gate.register_own(424243)
        os.environ["MCR_PC_FULL_CPU"] = "1"
        with mock.patch.object(pc_gate, "_set_priority_and_affinity") as m:
            self.assertTrue(pc_gate.apply(424243))
        m.assert_called_once_with(424243, pc_gate.BELOW_NORMAL, None)

    def test_a_process_the_gate_did_not_start_is_never_touched(self):
        # the user's launcher, their own game, their installed mc_serve: whatever pid, if the gate did not launch it, hands off
        for pid in (os.getpid(), 4, 999999):
            with mock.patch.object(pc_gate, "_set_priority_and_affinity") as m:
                self.assertFalse(pc_gate.apply(pid))
            m.assert_not_called()

    def test_off_means_nothing_is_changed(self):
        pc_gate.register_own(424244)
        os.environ["MCR_PC_GATE"] = "0"
        with mock.patch.object(pc_gate, "_set_priority_and_affinity") as m:
            self.assertFalse(pc_gate.apply(424244))
        m.assert_not_called()

    def test_a_failing_os_call_does_not_stop_the_run(self):
        pc_gate.register_own(424245)
        with mock.patch.object(pc_gate, "_set_priority_and_affinity", side_effect=OSError("gone")):
            self.assertFalse(pc_gate.apply(424245))

    def test_popen_launches_apply_to_exactly_the_child(self):
        with tempfile.TemporaryDirectory() as d, mock.patch.dict(os.environ, {"MCR_PC_LOCK_DIR": d}), \
                mock.patch.object(pc_gate, "_set_priority_and_affinity") as m:
            os.environ.pop(pc_gate.HOLDER_ENV, None)
            r = pc_gate.run([sys.executable, "-I", "-c", "print('hi')"], stdout=subprocess.PIPE, text=True)
            self.assertEqual(r.stdout.strip(), "hi")
        self.assertEqual(m.call_count, 1)
        self.assertNotEqual(m.call_args[0][0], os.getpid())
        self.assertEqual(m.call_args[0][1:], (pc_gate.BELOW_NORMAL, 0xFF00))

    def test_bgproc_background_launch_goes_through_the_gate(self):
        with tempfile.TemporaryDirectory() as d, mock.patch.dict(os.environ, {"MCR_PC_LOCK_DIR": d}), \
                mock.patch.object(pc_gate, "_set_priority_and_affinity") as m:
            os.environ.pop(pc_gate.HOLDER_ENV, None)
            r = bgproc.run_background([sys.executable, "-I", "-c", "print('x')"], stdout=subprocess.PIPE, text=True)
            self.assertEqual(r.stdout.strip(), "x")
            r = bgproc.run_game([sys.executable, "-I", "-c", "print('y')"], capture_output=True, text=True)
            self.assertEqual(r.stdout.strip(), "y")
            self.assertEqual(bgproc.call_game([sys.executable, "-I", "-c", "pass"]), 0)
        self.assertEqual(m.call_count, 3)

    def test_gate_off_launches_plainly(self):
        with tempfile.TemporaryDirectory() as d, mock.patch.dict(os.environ, {"MCR_PC_LOCK_DIR": d, "MCR_PC_GATE": "0"}), \
                mock.patch.object(pc_gate, "_set_priority_and_affinity") as m:
            r = pc_gate.run([sys.executable, "-I", "-c", "pass"])
            self.assertEqual(r.returncode, 0)
            self.assertEqual(os.listdir(d), [])
        m.assert_not_called()


class Lock(GateCase):
    def test_acquire_writes_holder_info_and_release_removes_it(self):
        self.assertTrue(pc_gate.acquire("my command"))
        info = pc_gate._read(self.lock_file())
        self.assertEqual(info["pid"], os.getpid())
        self.assertEqual(info["cmd"], "my command")
        self.assertEqual(os.environ[pc_gate.HOLDER_ENV], str(os.getpid()))
        pc_gate.release()
        self.assertFalse(self.lock_file().exists())
        self.assertNotIn(pc_gate.HOLDER_ENV, os.environ)

    def test_reentrant_within_a_process(self):
        pc_gate.acquire("a")
        pc_gate.acquire("b")  # a client plus its server
        pc_gate.release()
        self.assertTrue(self.lock_file().exists())
        pc_gate.release()
        self.assertFalse(self.lock_file().exists())

    def test_a_second_process_waits_then_times_out(self):
        pc_gate.acquire("holder")
        c = self.child(timeout=1.0)
        out, err = c.communicate(timeout=60)
        self.assertEqual(c.returncode, 3, err)
        self.assertEqual(out.strip(), "timeout")
        self.assertIn("waiting for the PC game slot", err)
        self.assertIn("holder", err)  # the log line names who holds it

    def test_a_second_process_gets_the_slot_after_the_release(self):
        pc_gate.acquire("holder")
        c = self.child()
        time.sleep(1.0)
        self.assertIsNone(c.poll())
        pc_gate.release()
        out, err = c.communicate(timeout=60)
        self.assertEqual(c.returncode, 0, err)
        self.assertIn("got", out)
        self.assertFalse(self.lock_file().exists())

    def test_waiters_are_served_in_arrival_order(self):
        pc_gate.acquire("holder")
        kids = []
        for i in range(3):
            kids.append(self.child(label=f"k{i}", hold=0.3))
            time.sleep(0.8)  # (interpreter start-up) so the arrival order is the loop order
        pc_gate.release()
        times = []
        for c in kids:
            out, err = c.communicate(timeout=120)
            self.assertEqual(c.returncode, 0, err)
            times.append(float(out.split("got")[1].split()[0]))
        self.assertEqual(times, sorted(times))

    def test_a_stale_lock_of_a_dead_pid_is_taken_over(self):
        dead = subprocess.Popen([sys.executable, "-I", "-c", "pass"])
        dead.wait()
        self.lock_file().write_text('{"pid": %d, "cmd": "old", "since": 1}' % dead.pid)
        t = time.time()
        self.assertTrue(pc_gate.acquire("new", timeout=10, poll=0.05))
        self.assertLess(time.time() - t, 5)
        self.assertEqual(pc_gate._read(self.lock_file())["cmd"], "new")

    def test_a_lock_without_a_heartbeat_is_taken_over(self):
        self.lock_file().write_text('{"pid": %d, "cmd": "hung", "since": 1}' % os.getpid())  # a live pid ...
        old = time.time() - 3600
        os.utime(self.lock_file(), (old, old))  # ... but silent for an hour
        self.assertTrue(pc_gate.acquire("new", timeout=10, poll=0.05))
        self.assertEqual(pc_gate._read(self.lock_file())["cmd"], "new")

    def test_a_live_holder_is_not_taken_over(self):
        self.lock_file().write_text('{"pid": %d, "cmd": "alive", "since": %f}' % (os.getpid(), time.time()))
        with self.assertRaises(TimeoutError):
            pc_gate.acquire("new", timeout=0.3, poll=0.05)
        self.assertEqual(pc_gate._read(self.lock_file())["cmd"], "alive")

    def test_slots_raise_the_session_limit(self):
        os.environ["MCR_PC_GAME_SLOTS"] = "2"
        pc_gate.acquire("one")
        c = self.child(label="two", hold=0.0, timeout=20)
        out, err = c.communicate(timeout=60)
        self.assertEqual(c.returncode, 0, err)  # the second slot was free
        pc_gate._S.count = 0
        os.environ["MCR_PC_GAME_SLOTS"] = "1"
        c = self.child(label="three", timeout=1.0)
        out, err = c.communicate(timeout=60)
        self.assertEqual(c.returncode, 3, err)

    def test_a_child_script_inherits_the_session(self):
        pc_gate.acquire("parent script")
        c = self.child(inherit=True, timeout=5)  # no deadlock: it runs under the parent's slot
        out, err = c.communicate(timeout=60)
        self.assertEqual(c.returncode, 0, err)
        self.assertEqual(pc_gate._read(self.lock_file())["cmd"], "parent script")

    def test_the_slot_is_held_while_a_launched_process_lives(self):
        with mock.patch.object(pc_gate, "_set_priority_and_affinity"):
            p = pc_gate.popen([sys.executable, "-I", "-c", "import time; time.sleep(1.5)"])
            self.assertTrue(self.lock_file().exists())
            c = self.child(timeout=0.5)
            out, err = c.communicate(timeout=60)
            self.assertEqual(c.returncode, 3, err)  # another script waits while the server / client runs
            p.wait()
            p._pc_watcher.join(10)
        self.assertFalse(self.lock_file().exists())

    def test_a_failed_launch_gives_the_slot_back(self):
        with self.assertRaises(OSError):
            pc_gate.popen([str(Path(self.tmp.name) / "no-such-program.exe")])
        self.assertFalse(self.lock_file().exists())

    def test_an_unusable_lock_dir_runs_ungated_with_a_warning(self):
        blocker = Path(self.tmp.name) / "file"
        blocker.write_text("x")
        os.environ["MCR_PC_LOCK_DIR"] = str(blocker / "sub")
        self.assertFalse(pc_gate.acquire("x"))

    def test_status_lists_holder_and_queue(self):
        pc_gate.acquire("held now")
        text = pc_gate.status()
        self.assertIn("held now", text)
        self.assertIn("queue: 0 waiting", text)


if __name__ == "__main__":
    unittest.main()
