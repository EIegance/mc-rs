#!/usr/bin/env python3
"""Unit tests for testpar's per-test hard timeout: the limit table and the kill of a test's whole process tree. The
"tests" here are tiny Python commands that sleep; no cargo, no VM.

Run: python -I tools/scripts/test_testpar.py
"""
import os
import subprocess
import sys
import tempfile
import time
import unittest
import unittest.mock
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import testpar  # noqa: E402

SLEEP = "import time; time.sleep(120)"


class ByBinary(unittest.TestCase):
    NAMES = ["oracle_breed", "oracle_attack", "oracle_breed_twice", "common_sense"]

    def test_pattern_selects_binaries_whose_name_contains_it(self):
        self.assertEqual(testpar.narrow_targets(self.NAMES, ["oracle_breed"]), ["oracle_breed", "oracle_breed_twice"])

    def test_the_test_part_after_the_colons_is_ignored(self):
        self.assertEqual(testpar.narrow_targets(self.NAMES, ["oracle_attack::hits_match"]), ["oracle_attack"])

    def test_several_patterns_and_none(self):
        self.assertEqual(testpar.narrow_targets(self.NAMES, ["oracle_attack", "common"]), ["common_sense", "oracle_attack"])
        self.assertEqual(testpar.narrow_targets(self.NAMES, ["no_such"]), [])

    @unittest.skipIf(os.name == "nt", "runs cargo metadata: the workspace check is for the Linux VM, never cargo on the PC")
    def test_the_real_workspace_lists_its_test_targets(self):
        names = testpar.test_target_names(testpar.ROOT, testpar.cargo_env())
        self.assertIn("oracle_breed", names)


def alive(pid):
    """True while the process exists (a zombie counts as gone: it has been killed)."""
    if os.name == "nt":
        out = subprocess.run(["tasklist", "/FI", f"PID eq {pid}", "/NH"], capture_output=True, text=True).stdout
        return str(pid) in out.split()
    try:
        os.kill(pid, 0)
    except OSError:
        return False
    try:
        with open(f"/proc/{pid}/stat") as f:
            return f.read().rsplit(")", 1)[1].split()[0] != "Z"
    except OSError:
        return True  # no /proc (not Linux): the signal probe says it exists


class Limits(unittest.TestCase):
    def test_profile_defaults(self):
        self.assertEqual(testpar.timeout_for("mc-core/lib::t", "release"), 600)
        self.assertEqual(testpar.timeout_for("mc-core/lib::t", "checked"), 1200)

    def test_soaks_get_the_long_limit(self):
        self.assertEqual(testpar.timeout_for("mc-server/oracle_soak::soak_matches_oracle", "checked"), 2400)
        self.assertEqual(testpar.timeout_for("mc-server/oracle_edgesoak::x", "release"), 2400)

    def test_mesh_bench_tests_get_the_long_limit(self):
        for t in ("level_slice_meshes_are_identical", "light_cache_meshes_are_identical", "fluid_cache_meshes_are_identical"):
            self.assertEqual(testpar.timeout_for(f"mc-client/mc-client::mesh_bench::{t}", "release"), 1500)
        self.assertEqual(testpar.timeout_for("mc-client/mc-client::other::t", "release"), 600)

    def test_override(self):
        self.assertEqual(testpar.timeout_for("mc-server/oracle_soak::x", "checked", 30), 30)
        self.assertIsNone(testpar.timeout_for("mc-core/lib::t", "release", 0))  # 0 = no limit


class Runner(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self._tmp.name)

    def tearDown(self):
        self._tmp.cleanup()

    def run_cmd(self, code, timeout):
        log = self.dir / "log.txt"
        with open(log, "w", encoding="utf-8") as f:
            rc, _, timed_out = testpar.run_limited([sys.executable, "-I", "-c", code], str(self.dir), dict(os.environ),
                                                   f, timeout)
        return rc, timed_out, log.read_text(encoding="utf-8")

    def test_finished_command_is_not_timed_out(self):
        rc, timed_out, log = self.run_cmd("print('done')", 60)
        self.assertEqual(rc, 0)
        self.assertFalse(timed_out)
        self.assertIn("done", log)
        self.assertNotIn("TIMEOUT", log)

    def test_sleeping_command_is_killed_at_the_limit(self):
        t0 = time.time()
        rc, timed_out, log = self.run_cmd(SLEEP, 1)
        self.assertTrue(timed_out)
        self.assertNotEqual(rc, 0)
        self.assertLess(time.time() - t0, 60)
        self.assertIn("TIMEOUT after 1 s", log)

    def test_whole_process_tree_is_killed(self):
        pidfile = self.dir / "child.pid"
        code = ("import subprocess, sys, time\n"
                f"p = subprocess.Popen([sys.executable, '-I', '-c', {SLEEP!r}])\n"
                f"open({str(pidfile)!r}, 'w').write(str(p.pid))\n"
                f"time.sleep(120)\n")
        rc, timed_out, _ = self.run_cmd(code, 5)
        self.assertTrue(timed_out)
        self.assertTrue(pidfile.exists(), "the grandchild never started")
        child = int(pidfile.read_text())
        for _ in range(50):  # the kill is asynchronous on Windows (taskkill returns once signalled)
            if not alive(child):
                break
            time.sleep(0.1)
        self.assertFalse(alive(child), f"grandchild {child} survived the timeout")


class SlotQueue(unittest.TestCase):
    """The ordered heavy-slot queue (compute-efficiency.md item 4): ticket order, classes, promotion, dead tickets."""

    def setUp(self):
        td = tempfile.TemporaryDirectory()
        self.addCleanup(td.cleanup)
        self.dir = Path(td.name)
        self.env = unittest.mock.patch.dict(os.environ, {"MCR_LOCK_DIR": str(self.dir), "MCR_HEAVY_SLOTS": "1"})
        self.env.start()
        self.addCleanup(self.env.stop)
        os.environ.pop("MCR_NO_HEAVY_LOCK", None)
        self.addCleanup(setattr, testpar, "_SLOT", testpar._SLOT)
        testpar._SLOT = None

    def test_classes(self):
        self.assertEqual(testpar.job_class(["x"], []), testpar.CLASS_K)
        self.assertEqual(testpar.job_class(["x"], ["p"]), testpar.CLASS_K)
        self.assertEqual(testpar.job_class([], ["p"]), testpar.CLASS_P)
        self.assertEqual(testpar.job_class([], []), testpar.CLASS_ALL)
        self.assertEqual(testpar.job_class(["x"], [], {"MCR_HEAVY_CLASS": "0"}), testpar.CLASS_LAND)
        self.assertEqual(testpar.job_class(["x"], [], {"MCR_HEAVY_CLASS": "junk"}), testpar.CLASS_K)

    def test_queue_order_class_then_age_and_promotion(self):
        now = 1_000_000.0

        def t(cls, age, pid):
            return f"{cls}-{int((now - age) * 1000)}-{pid}"
        order = testpar.queue_order([t(3, 100, 1), t(1, 10, 2), t(0, 5, 3), t(1, 50, 4), "stray", "a-b-c"], now)
        self.assertEqual(order, [t(0, 5, 3), t(1, 50, 4), t(1, 10, 2), t(3, 100, 1)])  # class, then the oldest
        # a workspace job that waited 41 min is class 1 and the oldest: ahead of the fresh -k job; never below class 0
        self.assertEqual(testpar.queue_order([t(1, 10, 2), t(3, 2500, 1)], now), [t(3, 2500, 1), t(1, 10, 2)])
        self.assertEqual(testpar.queue_order([t(0, 9000, 5), t(0, 10, 6)], now), [t(0, 9000, 5), t(0, 10, 6)])

    def test_dead_and_stale_tickets_are_dropped(self):
        q = self.dir / "q"
        q.mkdir()
        now = time.time()
        live = f"1-{int(now * 1000)}-{os.getpid()}"
        dead = f"1-{int(now * 1000)}-99999999"
        stale = f"1-{int((now - testpar.TICKET_STALE_S - 10) * 1000)}-{os.getpid()}"
        for n in (live, dead, stale, "notes.txt"):
            (q / n).write_text("", encoding="utf-8")
        got = testpar.live_tickets(q, now, alive=lambda pid: pid == os.getpid())
        self.assertEqual(got, [live])
        self.assertEqual(sorted(os.listdir(q)), sorted([live, "notes.txt"]))  # the dead and stale ones are deleted
        self.assertEqual(testpar.live_tickets(self.dir / "nope", now), [])

    def test_a_free_slot_is_taken_at_once_without_a_ticket(self):
        testpar.heavy_slot(slots=1, poll=0.01)
        self.assertIsNotNone(testpar._SLOT)
        testpar._SLOT.close()
        self.assertFalse((self.dir / "q").exists() and os.listdir(self.dir / "q"))

    def test_a_freed_slot_goes_to_the_lowest_class_not_the_first_waiter(self):
        import threading
        free = threading.Event()
        got = []

        def fake_slots(d, n):
            if not free.is_set():
                return None
            f = unittest.mock.Mock(slot_index=0)
            got.append(threading.current_thread().name)
            return f

        def waiter(cls):
            testpar.heavy_slot(slots=1, cls=cls, poll=0.01)

        q = self.dir / "q"
        with unittest.mock.patch.object(testpar, "_try_slots", fake_slots), unittest.mock.patch.dict(os.environ, {"MCR_NO_K_LANE": "1"}):  # the ticket order itself, without the short lane
            threads = []
            for name, cls in (("workspace", 3), ("subset", 2), ("k", 1)):  # arrival order: the high class first
                th = threading.Thread(target=waiter, args=(cls,), name=name, daemon=True)
                threads.append(th)
                th.start()
                for _ in range(300):  # its ticket is there
                    if q.exists() and len([n for n in os.listdir(q) if n.startswith(f"{cls}-")]) == 1:
                        break
                    time.sleep(0.01)
                time.sleep(0.02)
            free.set()
            for th in threads:
                th.join(10)
                testpar._SLOT = None  # the fake lock is not held: the next waiter may take its turn
        self.assertEqual(got, ["k", "subset", "workspace"])
        self.assertEqual(os.listdir(q), [])  # every ticket is gone

    def test_land_lane_ignores_busy_heavy_slots(self):
        holder = testpar._try_slots(self.dir, 1)  # every heavy slot is held (by an agent job of any version)
        self.addCleanup(holder.close)
        testpar.heavy_slot(slots=1, cls=testpar.CLASS_LAND, poll=0.01)  # returns at once: its own lock
        self.assertIsNotNone(testpar._SLOT)
        self.assertTrue((self.dir / testpar.LAND_LOCK).exists())
        self.assertFalse((self.dir / "q").exists() and os.listdir(self.dir / "q"))  # no ticket
        testpar._SLOT.close()

    def test_land_lane_is_one_land_at_a_time(self):
        import threading
        holder = testpar._try_slots(self.dir, 1, [testpar.LAND_LOCK])
        self.addCleanup(holder.close)
        th = threading.Thread(target=testpar.heavy_slot, kwargs={"slots": 1, "cls": 0, "poll": 0.01}, daemon=True)
        th.start()
        th.join(0.3)
        self.assertTrue(th.is_alive())  # the second land job waits for the first
        holder.close()
        th.join(10)
        self.assertFalse(th.is_alive())
        self.assertIsNotNone(testpar._SLOT)
        testpar._SLOT.close()

    def test_agent_class_still_waits_for_heavy_slots(self):
        holder = testpar._try_slots(self.dir, 1, [testpar.LAND_LOCK])  # a running land does not occupy an agent slot
        self.addCleanup(holder.close)
        testpar.heavy_slot(slots=1, cls=testpar.CLASS_K, poll=0.01)
        self.assertEqual(testpar._SLOT.slot_index, 0)
        testpar._SLOT.close()

    def test_k_job_takes_a_short_lane_while_every_heavy_slot_is_busy(self):
        holder = testpar._try_slots(self.dir, 1)  # the only heavy slot is held by a full run
        self.addCleanup(holder.close)
        testpar.heavy_slot(slots=1, cls=testpar.CLASS_K, poll=0.01)  # returns at once: k-0
        self.assertTrue((self.dir / "k-0.lock").exists())
        self.assertFalse((self.dir / "q").exists() and os.listdir(self.dir / "q"))  # no ticket
        k0 = testpar._SLOT
        testpar._SLOT = None
        testpar.heavy_slot(slots=1, cls=testpar.CLASS_K, poll=0.01)  # the second -k job: k-1
        self.assertTrue((self.dir / "k-1.lock").exists())
        testpar._SLOT.close()
        k0.close()

    def test_a_full_run_never_takes_a_short_lane(self):
        import threading
        holder = testpar._try_slots(self.dir, 1)  # the heavy slot is held; both short lanes are free
        self.addCleanup(holder.close)
        th = threading.Thread(target=testpar.heavy_slot, kwargs={"slots": 1, "cls": testpar.CLASS_ALL, "poll": 0.01}, daemon=True)
        th.start()
        th.join(0.3)
        self.assertTrue(th.is_alive())  # still waiting for a heavy slot
        holder.close()
        th.join(10)
        self.assertFalse(th.is_alive())
        testpar._SLOT.close()

    def test_k_job_with_both_lanes_busy_takes_a_free_heavy_slot(self):
        held = [testpar._try_slots(self.dir, 2, ["k-0.lock", "k-1.lock"]), None]
        held[1] = testpar._try_slots(self.dir, 2, ["k-0.lock", "k-1.lock"])
        self.assertTrue(all(held))
        for h in held:
            self.addCleanup(h.close)
        testpar.heavy_slot(slots=1, cls=testpar.CLASS_K, poll=0.01)
        self.assertTrue((self.dir / "heavy-0.lock").exists())
        testpar._SLOT.close()

    def test_default_workers_cap_the_k_job(self):
        self.assertEqual([testpar.default_workers(3, 16), testpar.default_workers(1, 16), testpar.default_workers(1, 3)], [14, 4, 1])

    def test_a_queued_job_without_a_follower_gives_up_but_a_fresh_lease_keeps_it(self):
        lease = self.dir / "lease"
        lease.write_text("", encoding="utf-8")
        with unittest.mock.patch.dict(os.environ, {"MCR_JOB_LEASE": str(lease)}):
            testpar._queue_wait(0.0)  # fresh: just sleeps
            old = time.time() - testpar.LEASE_TTL_S - 60
            os.utime(lease, (old, old))
            with self.assertRaises(SystemExit) as cm:
                testpar._queue_wait(0.0)
            self.assertEqual(cm.exception.code, 75)
        self.assertFalse(testpar.queue_lease_expired("", time.time()))  # no lease (a local run): never expires

    def test_expired_lease_ends_a_waiting_job_and_drops_its_ticket(self):
        holder = testpar._try_slots(self.dir, 1)
        self.addCleanup(holder.close)
        lease = self.dir / "lease"
        lease.write_text("", encoding="utf-8")
        old = time.time() - testpar.LEASE_TTL_S - 60
        os.utime(lease, (old, old))
        with unittest.mock.patch.dict(os.environ, {"MCR_JOB_LEASE": str(lease)}):
            with self.assertRaises(SystemExit):
                testpar.heavy_slot(slots=1, cls=testpar.CLASS_ALL, poll=0.01)
        q = self.dir / "q"
        self.assertEqual(os.listdir(q) if q.exists() else [], [])

    def test_tickets_vanish_when_the_wait_ends(self):
        holder = testpar._try_slots(self.dir, 1)  # the only slot is held
        self.addCleanup(holder.close)
        import threading
        th = threading.Thread(target=testpar.heavy_slot, kwargs={"slots": 1, "cls": 2, "poll": 0.01}, daemon=True)
        th.start()
        q = self.dir / "q"
        for _ in range(300):
            if q.exists() and os.listdir(q):
                break
            time.sleep(0.01)
        self.assertEqual(len(os.listdir(q)), 1)
        holder.close()  # the slot frees: the waiter takes it and drops its ticket
        th.join(10)
        self.assertFalse(th.is_alive())
        self.assertEqual(os.listdir(q), [])
        testpar._SLOT.close()


if __name__ == "__main__":
    unittest.main()
