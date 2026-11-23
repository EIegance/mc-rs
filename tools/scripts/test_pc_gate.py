"""Unit tests of pc_gate.py (the PC game gate: 3 sessions, benchmarks exclusive, below-normal priority, half the cores):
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
    pc_gate.acquire({label!r}, timeout={timeout}, poll=0.05, bench={bench})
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

    def child(self, label="child", timeout=30, hold=0.0, inherit=False, bench=False, env_extra=None):
        env = dict(os.environ)
        env.update(env_extra or {})
        if not inherit:
            env.pop(pc_gate.HOLDER_ENV, None)
        code = CHILD.format(scripts=str(HERE), label=label, timeout=timeout, hold=hold, bench=bench)
        return subprocess.Popen([sys.executable, "-I", "-c", code], stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, env=env)

    def lock_file(self, i=0):
        return Path(self.tmp.name) / ("pc-game.lock" if i == 0 else f"pc-game-{i}.lock")

    def held_slots(self):
        return [i for i in range(3) if self.lock_file(i).exists()]

    def queue_names(self):
        try:
            return os.listdir(Path(self.tmp.name) / "pc-game.q")
        except OSError:
            return []

    def wait_until(self, cond, secs=30):
        end = time.time() + secs
        while time.time() < end:
            if cond():
                return True
            time.sleep(0.05)
        return False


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
        with mock.patch.dict(os.environ, {"MCR_PC_GATE": "1", "MCR_PC_FULL_POWER": "1"}), mock.patch.object(pc_gate, "_allowed_mask", return_value=0xFFFF):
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


class LowPower(unittest.TestCase):
    """Item 5: EcoQoS, 4 cores, thread and frame caps; on by default, `--full-power` restores the plain behaviour."""

    def setUp(self):
        p = mock.patch.dict(os.environ, {"MCR_PC_GATE": "1"})
        p.start()
        self.addCleanup(p.stop)
        for k in ("MCR_PC_FULL_POWER", "MCR_PC_LOW_POWER", "MCR_PC_FULL_CPU", "MCR_PC_CPU_FRACTION", "MCR_PC_LOW_POWER_CORES", "MCR_PC_LOW_POWER_THREADS",
                  "MCR_PC_LOW_POWER_FPS", "MC_LOD_MESH_THREADS", "MC_LOD_SEED_THREADS", "MC_PERF_WORKERS", "MC_BG_FPS", "MCR_PC_POWER"):
            os.environ.pop(k, None)
        q = mock.patch.object(pc_gate, "_allowed_mask", return_value=0xFFFF)
        q.start()
        self.addCleanup(q.stop)

    def test_on_by_default_four_highest_cores(self):
        self.assertTrue(pc_gate.low_power())
        pol = pc_gate.policy()
        self.assertTrue(pol.eco)
        self.assertEqual(pol.mask, 0xF000)
        self.assertIn("LOW POWER", pol.describe())

    def test_cores_are_configurable_and_never_above_the_fraction(self):
        os.environ["MCR_PC_LOW_POWER_CORES"] = "6"
        self.assertEqual(pc_gate.policy().mask, 0xFC00)
        os.environ["MCR_PC_LOW_POWER_CORES"] = "12"  # the half-machine rule stays
        self.assertEqual(pc_gate.policy().mask, 0xFF00)
        os.environ["MCR_PC_LOW_POWER_CORES"] = "1"
        self.assertEqual(pc_gate.policy().mask, 0x8000)
        os.environ["MCR_PC_LOW_POWER_CORES"] = "x"
        self.assertEqual(pc_gate.policy().mask, 0xF000)

    def test_a_small_machine_keeps_at_least_one_core_and_a_sparse_mask_its_highest(self):
        with mock.patch.object(pc_gate, "_allowed_mask", return_value=0b1010_1010):
            self.assertEqual(pc_gate.policy().mask, 0b1010_0000)  # fraction 0.5 of 4 allowed = 2 cores
        with mock.patch.object(pc_gate, "_allowed_mask", return_value=0b11):
            self.assertEqual(pc_gate.policy().mask, 0b10)
        with mock.patch.object(pc_gate, "_allowed_mask", return_value=0b1):
            self.assertIsNone(pc_gate.policy().mask)
        self.assertEqual(pc_gate.cpu_mask_n(0xFFFF, 4), 0xF000)
        self.assertIsNone(pc_gate.cpu_mask_n(0xF, 8))
        self.assertIsNone(pc_gate.cpu_mask_n(0, 4))

    def test_full_cpu_still_opts_out_of_the_mask_but_keeps_eco(self):
        os.environ["MCR_PC_FULL_CPU"] = "1"
        pol = pc_gate.policy()
        self.assertIsNone(pol.mask)
        self.assertTrue(pol.eco)

    def test_full_power_restores_todays_behaviour(self):
        os.environ["MCR_PC_FULL_POWER"] = "1"
        self.assertFalse(pc_gate.low_power())
        pol = pc_gate.policy()
        self.assertFalse(pol.eco)
        self.assertEqual(pol.mask, 0xFF00)
        env = pc_gate.low_power_env({"A": "1"})
        self.assertEqual(env, {"A": "1", "MCR_PC_POWER": "full"})  # no caps
        os.environ.pop("MCR_PC_FULL_POWER")
        os.environ["MCR_PC_LOW_POWER"] = "0"
        self.assertFalse(pc_gate.low_power())

    def test_the_child_environment_gets_the_caps_and_keeps_explicit_values(self):
        env = pc_gate.low_power_env({"PATH": "p", "MC_LOD_MESH_THREADS": "5"})
        self.assertEqual(env["MC_LOD_MESH_THREADS"], "5")  # the caller's own value wins
        self.assertEqual((env["MC_LOD_SEED_THREADS"], env["MC_PERF_WORKERS"], env["MC_BG_FPS"], env["MCR_PC_POWER"]), ("2", "2", "30", "low"))
        self.assertEqual(env["PATH"], "p")
        os.environ["MCR_PC_LOW_POWER_THREADS"] = "3"
        os.environ["MCR_PC_LOW_POWER_FPS"] = "500"  # the client takes 1..60
        env = pc_gate.low_power_env({})
        self.assertEqual((env["MC_LOD_SEED_THREADS"], env["MC_BG_FPS"]), ("3", "60"))
        os.environ["MCR_PC_GATE"] = "0"
        self.assertNotIn("MC_BG_FPS", pc_gate.low_power_env({}))  # gate off: nothing added

    def test_with_holder_carries_the_caps_and_the_holder(self):
        with mock.patch.dict(os.environ, {pc_gate.HOLDER_ENV: "77"}):
            env = pc_gate.with_holder(None)
        self.assertEqual(env[pc_gate.HOLDER_ENV], "77")
        self.assertEqual(env["MC_BG_FPS"], "30")

    def test_apply_asks_for_eco_only_in_low_power(self):
        pc_gate.register_own(424250)
        with mock.patch.object(pc_gate, "_set_priority_and_affinity") as m:
            self.assertTrue(pc_gate.apply(424250))
        m.assert_called_once_with(424250, pc_gate.BELOW_NORMAL, 0xF000, eco=True)

    def test_popen_child_gets_the_env_and_the_eco_call(self):
        with tempfile.TemporaryDirectory() as d, mock.patch.dict(os.environ, {"MCR_PC_LOCK_DIR": d}), \
                mock.patch.object(pc_gate, "_set_priority_and_affinity") as m:
            os.environ.pop(pc_gate.HOLDER_ENV, None)
            r = pc_gate.run([sys.executable, "-I", "-c", "import os; print(os.environ['MC_BG_FPS'], os.environ['MCR_PC_POWER'])"], stdout=subprocess.PIPE, text=True)
        self.assertEqual(r.stdout.split(), ["30", "low"])
        self.assertEqual(m.call_args.kwargs, {"eco": True})

    def test_cli_full_power_flag(self):
        with tempfile.TemporaryDirectory() as d, mock.patch.dict(os.environ, {"MCR_PC_LOCK_DIR": d}), mock.patch.object(pc_gate, "_set_priority_and_affinity"):
            os.environ.pop(pc_gate.HOLDER_ENV, None)
            code = "import os,sys; sys.exit(0 if os.environ['MCR_PC_POWER'] == 'full' and 'MC_BG_FPS' not in os.environ else 7)"
            self.assertEqual(pc_gate.main(["run", "--full-power", "--", sys.executable, "-I", "-c", code]), 0)
            os.environ.pop("MCR_PC_FULL_POWER", None)

    def test_mark_bench_full_power(self):
        with mock.patch.dict(os.environ, {}):
            bgproc.mark_bench(full_power=True)
            self.assertEqual(os.environ["MCR_PC_FULL_POWER"], "1")
            self.assertFalse(pc_gate.low_power())

    @unittest.skipUnless(os.name == "nt", "EcoQoS is a Windows call")
    def test_eco_call_is_skipped_when_the_api_is_missing_or_fails(self):
        class K:  # a kernel32 without SetProcessInformation (old Windows)
            pass
        self.assertFalse(pc_gate._win_eco(K(), 1))

    def test_a_failing_eco_call_never_fails_the_launch(self):
        # `_win_apply` logs and goes on when EcoQoS is unavailable; the process limits are applied regardless
        pc_gate.register_own(424251)
        with mock.patch.object(pc_gate, "_set_priority_and_affinity", side_effect=OSError("no rights")):
            self.assertFalse(pc_gate.apply(424251))  # an OS failure is logged, the run goes on


class Priority(unittest.TestCase):
    def setUp(self):
        p = mock.patch.dict(os.environ, {"MCR_PC_GATE": "1", "MCR_PC_CPU_FRACTION": "0.5", "MCR_PC_FULL_POWER": "1"})  # (full power: the plain item 2 and 3 behaviour)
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
        c = self.child(label="two", hold=3.0, timeout=20)
        self.assertTrue(self.wait_until(lambda: self.lock_file(0).exists() and self.lock_file(1).exists()))
        c3 = self.child(label="three", timeout=1.0)
        out, err = c3.communicate(timeout=60)
        self.assertEqual(c3.returncode, 3, err)  # both slots are taken
        out, err = c.communicate(timeout=60)
        self.assertEqual(c.returncode, 0, err)  # the second slot was free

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


class Slots(GateCase):
    """The multi-slot gate: 3 normal sessions, exclusive benchmarks, FIFO, coexistence with the old one-slot code."""

    def setUp(self):
        super().setUp()
        os.environ["MCR_PC_GAME_SLOTS"] = "3"
        os.environ.pop("MCR_PC_BENCH", None)

    def test_the_default_is_three_slots(self):
        os.environ.pop("MCR_PC_GAME_SLOTS")
        self.assertEqual(pc_gate.slots(), 3)

    def test_three_normal_sessions_run_together_a_fourth_waits(self):
        kids = [self.child(label=f"k{i}", hold=4.0) for i in range(2)]
        self.assertTrue(self.wait_until(lambda: len(self.held_slots()) == 2))
        self.assertTrue(pc_gate.acquire("third", timeout=10, poll=0.05))
        self.assertEqual(len(self.held_slots()), 3)
        c = self.child(label="fourth", timeout=0.8)
        out, err = c.communicate(timeout=60)
        self.assertEqual(c.returncode, 3, err)  # no slot for it
        pc_gate.release()
        for k in kids:
            out, err = k.communicate(timeout=60)
            self.assertEqual(k.returncode, 0, err)
        self.assertEqual(self.held_slots(), [])

    def test_a_fourth_session_gets_a_slot_when_one_ends(self):
        kids = [self.child(label=f"k{i}", hold=2.0) for i in range(3)]
        self.assertTrue(self.wait_until(lambda: len(self.held_slots()) == 3))
        c = self.child(label="fourth", timeout=30)
        out, err = c.communicate(timeout=60)
        self.assertEqual(c.returncode, 0, err)
        for k in kids:
            k.communicate(timeout=60)

    def test_a_bench_waits_for_everybody_then_runs_alone(self):
        pc_gate.acquire("normal")
        b = self.child(label="the bench", bench=True, hold=3.0, timeout=60)
        time.sleep(1.0)
        self.assertIsNone(b.poll())
        self.assertEqual(self.held_slots(), [2])  # only the normal session (it took the highest slot); the bench holds nothing yet
        pc_gate.release()
        self.assertTrue(self.wait_until(lambda: len(self.held_slots()) == 3))
        for i in range(3):
            info = pc_gate._read(self.lock_file(i))
            self.assertTrue(info["bench"])
            self.assertEqual(info["cmd"], "the bench")
        c = self.child(label="screenshots", timeout=0.8)
        out, err = c.communicate(timeout=60)
        self.assertEqual(c.returncode, 3, err)  # normal sessions wait while the bench runs
        out, err = b.communicate(timeout=60)
        self.assertEqual(b.returncode, 0, err)
        self.assertEqual(self.held_slots(), [])

    def test_normal_takers_wait_behind_a_queued_bench(self):
        pc_gate.acquire("normal")  # one slot used, two free
        b = self.child(label="the bench", bench=True, hold=1.0, timeout=60)
        self.assertTrue(self.wait_until(lambda: any(n.endswith(".bench.q") for n in self.queue_names())))
        late = self.child(label="late normal", timeout=1.0)
        out, err = late.communicate(timeout=60)
        self.assertEqual(late.returncode, 3, err)  # free slots, but the bench is ahead of it in the queue
        self.assertIn("waiting", err)
        pc_gate.release()
        out, err = b.communicate(timeout=60)
        self.assertEqual(b.returncode, 0, err)

    def test_a_normal_taker_ahead_of_a_bench_is_served_first(self):
        kids = [self.child(label=f"k{i}", hold=3.0) for i in range(3)]
        self.assertTrue(self.wait_until(lambda: len(self.held_slots()) == 3))
        n = self.child(label="normal waiting", hold=0.2, timeout=60)
        self.assertTrue(self.wait_until(lambda: len(self.queue_names()) == 1))
        b = self.child(label="the bench", bench=True, hold=0.2, timeout=60)
        out_n, err_n = n.communicate(timeout=120)
        out_b, err_b = b.communicate(timeout=120)
        self.assertEqual((n.returncode, b.returncode), (0, 0), err_n + err_b)
        self.assertLess(float(out_n.split("got")[1].split()[0]), float(out_b.split("got")[1].split()[0]))
        for k in kids:
            k.communicate(timeout=60)

    def test_a_stale_bench_and_stale_slots_are_taken_over(self):
        dead = subprocess.Popen([sys.executable, "-I", "-c", "pass"])
        dead.wait()
        for i in (0, 1, 2):
            self.lock_file(i).write_text('{"pid": %d, "cmd": "old bench", "since": 1, "bench": true}' % dead.pid)
        self.assertTrue(pc_gate.acquire("new bench", timeout=10, poll=0.05, bench=True))
        self.assertEqual([pc_gate._read(self.lock_file(i))["cmd"] for i in range(3)], ["new bench"] * 3)
        pc_gate.release()
        self.assertEqual(self.held_slots(), [])
        self.lock_file(1).write_text('{"pid": %d, "cmd": "hung", "since": 1}' % os.getpid())  # a live pid, silent for an hour
        old = time.time() - 3600
        os.utime(self.lock_file(1), (old, old))
        self.assertTrue(pc_gate.acquire("normal", timeout=10, poll=0.05))

    def test_a_live_normal_holder_blocks_a_bench(self):
        self.lock_file(1).write_text('{"pid": %d, "cmd": "alive", "since": %f}' % (os.getpid(), time.time()))
        with self.assertRaises(TimeoutError):
            pc_gate.acquire("bench", timeout=0.4, poll=0.05, bench=True)
        self.assertEqual(self.held_slots(), [1])

    def test_old_one_slot_code_coexists(self):
        old = {"MCR_PC_GAME_SLOTS": "1"}  # what a worktree with the old gate does: slot 0 only
        pc_gate.acquire("new normal")
        self.assertEqual(self.held_slots(), [2])  # the new code leaves slot 0 for the old one
        c = self.child(label="old normal", hold=0.0, timeout=5, env_extra=old)
        out, err = c.communicate(timeout=60)
        self.assertEqual(c.returncode, 0, err)  # it got slot 0 beside the new session
        pc_gate.release()
        b = self.child(label="new bench", bench=True, hold=2.5, timeout=30)
        self.assertTrue(self.wait_until(lambda: len(self.held_slots()) == 3))
        o = self.child(label="old normal 2", timeout=0.8, env_extra=old)
        out, err = o.communicate(timeout=60)
        self.assertEqual(o.returncode, 3, err)  # slot 0 is held by the bench: the old code waits
        b.communicate(timeout=60)
        # an old holder of slot 0 blocks a new bench; the old holder's file format is read as before
        self.lock_file(0).write_text('{"pid": %d, "cmd": "old holder", "since": %f}' % (os.getpid(), time.time()))
        with self.assertRaises(TimeoutError):
            pc_gate.acquire("new bench", timeout=0.4, poll=0.05, bench=True)

    def test_status_shows_slots_bench_and_queue(self):
        b = self.child(label="a bench", bench=True, hold=2.0)
        self.assertTrue(self.wait_until(lambda: len(self.held_slots()) == 3))
        c = self.child(label="queued normal", timeout=30)
        self.assertTrue(self.wait_until(lambda: len(self.queue_names()) == 1))
        text = pc_gate.status()
        self.assertIn("slots in use: 3 of 3", text)
        self.assertIn("slot 2: BENCH", text)
        self.assertIn("queue: 1 waiting", text)
        self.assertIn("queued normal", text)
        b.communicate(timeout=60)
        c.communicate(timeout=60)
        self.assertIn("slots in use: 0 of 3", pc_gate.status())

    def test_popen_bench_holds_every_slot_until_the_process_ends(self):
        with mock.patch.object(pc_gate, "_set_priority_and_affinity"):
            p = pc_gate.popen([sys.executable, "-I", "-c", "import time; time.sleep(1.2)"], bench=True)
            self.assertEqual(self.held_slots(), [0, 1, 2])
            p.wait()
            p._pc_watcher.join(10)
            self.assertEqual(self.held_slots(), [])
            os.environ["MCR_PC_BENCH"] = "1"  # the marker of a bench script (bgproc.mark_bench) does the same
            p = pc_gate.popen([sys.executable, "-I", "-c", "pass"])
            self.assertEqual(self.held_slots(), [0, 1, 2])
            p.wait()
            p._pc_watcher.join(10)

    def test_mark_bench_sets_the_environment_marker(self):
        with mock.patch.dict(os.environ):
            bgproc.mark_bench()
            self.assertTrue(pc_gate.bench_env())
        self.assertFalse(pc_gate.bench_env({"MCR_PC_BENCH": "0"}))


if __name__ == "__main__":
    unittest.main()
