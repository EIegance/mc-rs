#!/usr/bin/env python3
"""Unit tests of the VM disk budget (docs/ref/VM-DISK.md): vm_disk.py's leases, profile stamp and target prep, and the parts of
remote.py that use them (admission with leases, the wait for room, the lease rules of the GC). Nothing here touches a VM.

Run: python -I tools/scripts/test_vm_disk.py
"""
import doctest
import io
import os
import shutil
import subprocess
import sys
import tempfile
import time
import unittest
from contextlib import redirect_stdout
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
os.environ["MCR_LEASE_DIR"] = tempfile.mkdtemp(prefix="mcr-leases-")  # never the PC's real leases
import remote  # noqa: E402
import vm_disk  # noqa: E402

GB = vm_disk.GB


def git_bash():
    """A POSIX bash that is not WSL (on this PC a bare `bash` in a subprocess is WSL), or None."""
    if os.name != "nt":
        return shutil.which("bash")
    for p in (r"C:\Program Files\Git\bin\bash.exe", r"C:\Program Files\Git\usr\bin\bash.exe"):
        if os.path.exists(p):
            return p
    return None


class Leases(unittest.TestCase):
    def setUp(self):
        self.d = Path(tempfile.mkdtemp(prefix="mcr-lease-test-"))
        self.addCleanup(shutil.rmtree, self.d, True)

    def test_hold_read_release(self):
        l = vm_disk.Lease("s-agent-a", "test", "gcp", self.d, beat_s=3600)
        self.addCleanup(l.release)
        got = vm_disk.read_leases(d=self.d)
        self.assertEqual([(x["name"], x["what"], x["vm"], x["pid"]) for x in got], [("s-agent-a", "test", "gcp", os.getpid())])
        l.release()
        self.assertEqual(vm_disk.read_leases(d=self.d), [])
        l.release()  # twice is fine (atexit runs it again)

    def test_stale_lease_does_not_count_and_is_pruned_late(self):
        l = vm_disk.Lease("s-agent-a", "preland", None, self.d, beat_s=3600)
        self.addCleanup(l.release)
        now = time.time()
        self.assertEqual(len(vm_disk.read_leases(now + vm_disk.LEASE_STALE_S - 5, self.d)), 1)
        self.assertEqual(vm_disk.read_leases(now + vm_disk.LEASE_STALE_S + 5, self.d), [])
        self.assertTrue(l.path.exists())  # a short stall of the PC must not lose the file
        self.assertEqual(vm_disk.read_leases(now + vm_disk.LEASE_PRUNE_S + 5, self.d), [])
        self.assertFalse(l.path.exists())

    def test_heartbeat_keeps_it_fresh(self):
        l = vm_disk.Lease("s-agent-a", "test", "gcp", self.d, beat_s=0.05)
        self.addCleanup(l.release)
        old = time.time() - 1000
        os.utime(l.path, (old, old))
        deadline = time.time() + 5
        while time.time() < deadline and l.path.stat().st_mtime < old + 500:
            time.sleep(0.02)
        self.assertGreater(l.path.stat().st_mtime, old + 500)
        l.path.unlink()  # removed by hand: the next beat writes it again
        deadline = time.time() + 5
        while time.time() < deadline and not l.path.exists():
            time.sleep(0.02)
        self.assertTrue(l.path.exists())

    def test_torn_file_still_counts(self):
        (self.d / "s-agent-q~test~77.json").write_text("{", encoding="utf-8")
        got = vm_disk.read_leases(d=self.d)
        self.assertEqual([(x["name"], x["what"], x["vm"]) for x in got], [("s-agent-q", "test", None)])

    def test_missing_dir(self):
        self.assertEqual(vm_disk.read_leases(d=self.d / "nope"), [])

    def test_snapname_is_remotes(self):
        for n in ("agent-ab12", "Minecraft Rewrite", "x" * 60):
            self.assertEqual(vm_disk.snapname(n), remote.snapname_for(n))


class LeanEnv(unittest.TestCase):
    def test_start_job_exports_lean_profile_for_test_jobs_only(self):
        seen = []
        with mock.patch.object(remote, "ssh", lambda vm, cmd, stdin=None, **k: seen.append(stdin.decode()) or (0, b"started", b"")), \
                mock.patch.dict(os.environ, {"MCR_VM_DEBUG": ""}):
            remote.start_job("gcp", "test", "s-x", "f" * 40, "true")
            remote.start_job("gcp", "cross", "s-x", "f" * 40, "true")
            remote.start_job("gcp", "test", "s-x", "f" * 40, "true", {"CARGO_PROFILE_RELEASE_DEBUG": "1"})
        self.assertIn('export CARGO_PROFILE_RELEASE_DEBUG="0"', seen[0])
        self.assertIn('export CARGO_PROFILE_DIST_DEBUG="1"', seen[0])  # a player build keeps its line tables whatever inherits
        self.assertNotIn("CARGO_PROFILE", seen[1])
        self.assertIn('export CARGO_PROFILE_RELEASE_DEBUG="1"', seen[2])  # the job's own env wins
        self.assertNotIn('export CARGO_PROFILE_RELEASE_DEBUG="0"', seen[2])

    def test_stamp_follows_the_exports(self):
        with mock.patch.dict(os.environ, {"MCR_VM_DEBUG": ""}):
            lean = remote.target_prep(["target-s-x"], "test", {})
        with mock.patch.dict(os.environ, {"MCR_VM_DEBUG": "1"}):
            full = remote.target_prep(["target-s-x"], "test", {})
        self.assertIn("MCR_PROFILE_SIG=lean-", lean)
        self.assertIn("MCR_PROFILE_SIG=default ", full)

    def test_jobs_prep_their_dirs_before_cargo(self):
        a = mock.Mock(vm="gcp", args=["--profile", "release"], no_goldens=False, force_disk=False, dry_run=False, no_sccache=False,
                      package=["mc-core"], one_pass=True)
        bodies = []
        with mock.patch.object(remote, "resolve_vm", return_value="gcp"), mock.patch.object(remote, "snapshot_commit", return_value="a" * 40), \
                mock.patch.object(remote, "sync"), mock.patch.object(remote, "scp_from"), mock.patch.object(vm_disk, "hold") as hold, \
                mock.patch.object(remote, "snapname_for_cwd", return_value="s-agent-x"), \
                mock.patch.object(remote, "run", lambda vm, kind, snap, sha, body, env=None: bodies.append(body) or ("j", 0)), \
                redirect_stdout(io.StringIO()):
            remote.cmd_test(a)
            remote.cmd_clippy(a)
        self.assertLess(bodies[0].index("mcr_target_prep target-s-agent-x\n"), bodies[0].index("testpar.py"))
        self.assertLess(bodies[1].index("mcr_target_prep target-s-agent-x-clippy-perf\n"), bodies[1].index("flock -w"))
        self.assertEqual([c.args for c in hold.call_args_list], [("s-agent-x", "test", "gcp"), ("s-agent-x", "clippy", None)])


@unittest.skipUnless(git_bash(), "no POSIX bash")
class TargetPrepShell(unittest.TestCase):
    """The prep function run for real, with HOME in a temp dir (flock / nice replaced by shims where Git Bash lacks them)."""
    SHIM = ("command -v flock >/dev/null 2>&1 || flock() { :; }\ncommand -v nice >/dev/null 2>&1 || nice() { shift 2; \"$@\"; }\n"
            "set -e\n")

    def run_prep(self, home, sig, cap, in_use="in_use() { false; }"):
        script = self.SHIM + vm_disk.target_prep_sh(["target-s-a"], sig, cap, in_use) + "echo PREP-DONE\n"
        f = Path(home) / "job.sh"
        f.write_text(script, encoding="utf-8", newline="\n")
        env = dict(os.environ, HOME=Path(home).as_posix(), MSYS_NO_PATHCONV="1")
        p = subprocess.run([git_bash(), f.as_posix()], capture_output=True, text=True, env=env, timeout=120)
        self.assertIn("PREP-DONE", p.stdout, p.stderr)  # it never ends the job (set -e)
        return p.stdout

    def setUp(self):
        self.home = tempfile.mkdtemp(prefix="mcr-prep-")
        self.addCleanup(shutil.rmtree, self.home, True)
        self.t = Path(self.home) / "mcwt" / "target-s-a"

    def test_new_dir_gets_the_stamp(self):
        self.run_prep(self.home, "lean-1", 90)
        self.assertEqual((self.t / ".mcr-profile").read_text().strip(), "lean-1")

    def test_same_stamp_keeps_the_dir(self):
        self.run_prep(self.home, "lean-1", 90)
        (self.t / "release").mkdir()
        (self.t / "release" / "x.rlib").write_text("x")
        out = self.run_prep(self.home, "lean-1", 90)
        self.assertTrue((self.t / "release" / "x.rlib").exists())
        self.assertNotIn("wiped", out)

    def test_other_stamp_or_none_wipes_the_whole_dir(self):
        for stamp in ("default", None):
            (self.t / "release" / ".fingerprint").mkdir(parents=True)
            (self.t / "release" / "x.rlib").write_text("x")
            if stamp:
                (self.t / ".mcr-profile").write_text(stamp + "\n", newline="\n")
            else:  # a dir from before the stamps
                (self.t / ".mcr-profile").unlink(missing_ok=True)
            out = self.run_prep(self.home, "lean-1", 90)
            self.assertIn("built with other profile settings: wiped whole", out)
            self.assertEqual(sorted(x.name for x in self.t.iterdir()), [".mcr-profile"])  # nothing partial is left
            self.assertEqual((self.t / ".mcr-profile").read_text().strip(), "lean-1")

    def test_in_use_dir_is_kept(self):
        (self.t / "release").mkdir(parents=True)
        (self.t / "release" / "x.rlib").write_text("x")
        out = self.run_prep(self.home, "lean-1", 90, 'in_use() { [ "$1" = target-s-a ]; }')
        self.assertIn("a running process uses it: kept", out)
        self.assertTrue((self.t / "release" / "x.rlib").exists())

    def test_over_the_cap_recycles(self):
        self.run_prep(self.home, "lean-1", 90)
        with open(self.t / "big", "wb") as fh:
            fh.write(b"\0" * (3 << 20))
        self.assertNotIn("wiped", self.run_prep(self.home, "lean-1", 90))
        self.assertTrue((self.t / "big").exists())
        script_cap_kb = vm_disk.TARGET_PREP_FN.replace("MCR_RECYCLE_GB * 1048576", "MCR_RECYCLE_GB * 1024")  # the cap in MiB here
        with mock.patch.object(vm_disk, "TARGET_PREP_FN", script_cap_kb):
            out = self.run_prep(self.home, "lean-1", 2)
            self.assertIn("over the 2 GB cap: wiped whole", out)
            self.assertFalse((self.t / "big").exists())
            with open(self.t / "big", "wb") as fh:
                fh.write(b"\0" * (3 << 20))
            self.assertNotIn("wiped", self.run_prep(self.home, "lean-1", 0))  # 0 = never by size


class GcLeases(unittest.TestCase):
    E = staticmethod(lambda n, idle, gb, use=False: {"name": n, "idle": idle, "bytes": gb * GB, "in_use": use})

    def test_leased_dir_never_goes(self):
        es = [self.E("s-agent-a", 900, 1), self.E("target-s-agent-a", 900, 100), self.E("target-s-agent-a-clippy-perf", 900, 7),
              self.E("target-s-agent-ab", 900, 50)]
        plan = remote.gc_plan(es, 0, set(), target=10**6 * GB, leased={"s-agent-a"})
        self.assertEqual([n for n, _ in plan], ["target-s-agent-ab"])  # the id prefix does not protect a neighbour
        plan = remote.gc_plan(es, 0, {"a", "ab"}, target=10**6 * GB, leased={"s-agent-a"}, aware={"a", "ab"})
        self.assertEqual([n for n, _ in plan], ["target-s-agent-ab"])

    def test_worktree_agents_second_and_only_lease_aware_ones(self):
        es = [self.E("target-s-agent-old", 999, 100), self.E("target-s-agent-new", 50, 100), self.E("s-agent-new", 50, 1),
              self.E("target-s-agent-young", 44, 100), self.E("target-s-agent-gone", 31, 100)]
        live, aware = {"old", "new", "young"}, {"new", "young"}
        plan = remote.gc_plan(es, 0, live, target=10**6 * GB, aware=aware)
        self.assertEqual([n for n, _ in plan], ["target-s-agent-gone", "target-s-agent-new"])
        # the first tier is enough: no worktree agent's dir is touched
        self.assertEqual([n for n, _ in remote.gc_plan(es, 0, live, target=90 * GB, aware=aware)], ["target-s-agent-gone"])
        # without `aware` (the callers before this change): exactly the old plan
        self.assertEqual([n for n, _ in remote.gc_plan(es, 0, live, target=10**6 * GB)], ["target-s-agent-gone"])

    def test_orphans_of_worktree_agents_go_unless_leased_busy_recent_or_the_coordinators(self):
        E = self.E
        es = [E("target-s-agent-gone", 500, 30), E("target-s-agent-gone-clippy-perf", 400, 10), E("cross-out-s-agent-gone-x", 900, 2),
              E("cross-out-s-agent-gone-x-lodvh", 800, 2), E("atm6-scene-s-agent-gone", 700, 1),
              E("target-s-agent-here", 999, 30), E("s-agent-here", 999, 1),  # the workspace is still there: not an orphan
              E("target-s-agent-lease", 999, 30), E("cross-out-s-agent-lease-x", 999, 2),  # the id holds a lease
              E("cross-out-s-agent-busy-x", 999, 2, True), E("cross-out-s-agent-new-x", 119, 2),
              E("target-s-Minecraft_Rewrite", 999, 40), E("cross-out-s-Minecraft_Rewrite-x", 999, 2), E("target-verify", 999, 9),
              E("target-s-agent-ov", 999, 5)]
        live = {"gone", "here", "lease", "busy", "new", "ov"}  # every one of them still has a PC worktree
        plan = remote.gc_plan(es, 0, live, protected={"target-s-agent-ov"}, leased={"s-agent-lease"}, orphans=True, all_orphans=True)
        self.assertEqual([n for n, _ in plan], ["cross-out-s-agent-gone-x", "cross-out-s-agent-gone-x-lodvh", "atm6-scene-s-agent-gone", "target-s-agent-gone",
                                                 "target-s-agent-gone-clippy-perf"])  # oldest first
        # the same list without the switch: the old plan, no orphan goes
        self.assertEqual(remote.gc_plan(es, 0, live, leased={"s-agent-lease"}), [])
        # the auto GC stops at the target, the manual one (all_orphans) does not
        self.assertEqual([n for n, _ in remote.gc_plan(es, 0, live, protected={"target-s-agent-ov"}, target=2 * GB, orphans=True, leased={"s-agent-lease"})], ["cross-out-s-agent-gone-x"])

    def test_orphan_names_and_the_remove_script(self):
        self.assertIsNone(remote.per_agent_dir("s-Minecraft_Rewrite-x"))
        self.assertIsNone(remote.per_agent_dir("target-s-Minecraft_Rewrite"))
        self.assertEqual(remote.per_agent_dir("cross-out-s-agent-a1-x-v2"), ("cross-out-", "a1"))
        self.assertEqual(remote.gc_orphans([]), [])
        self.assertIn("*s-agent-*", remote.LIST_DIRS)
        self.assertIn('[ ! -L "$d" ]', remote.LIST_DIRS)  # a symlink is never listed
        self.assertIn("--one-file-system", remote.MERGED_REMOVE_SH)
        self.assertIn('-L "$d"', remote.MERGED_REMOVE_SH)
        self.assertIn("s-Minecraft_Rewrite", remote.MERGED_REMOVE_SH)  # refused by name

    def test_gc_agent_dirs_reads_the_leases(self):
        listing = ("DF /dev/sda1 800000000000 790000000000 10000000000 99% /\n"
                   "DIR target-s-agent-a 500 104857600 0\nDIR target-s-agent-b 500 104857600 0\n")
        d = Path(tempfile.mkdtemp(prefix="mcr-lease-test-"))
        self.addCleanup(shutil.rmtree, d, True)
        removed = []
        with mock.patch.dict(os.environ, {"MCR_LEASE_DIR": str(d)}), \
                mock.patch.object(remote, "local_agent_worktrees", return_value=set()), \
                mock.patch.object(remote, "ssh", return_value=(0, listing.encode(), b"")), \
                mock.patch.object(remote, "remove_vm_dirs", lambda vm, names: removed.extend(names) or (0, [])), \
                mock.patch.object(remote, "free_bytes", return_value=110 * GB), redirect_stdout(io.StringIO()) as out:
            l = vm_disk.Lease("s-agent-a", "preland", None, d, beat_s=3600)
            self.addCleanup(l.release)
            self.assertEqual(remote.gc_agent_dirs("gcp", 10 * GB), 110 * GB)
            self.assertEqual(removed, ["target-s-agent-b"])
            self.assertIn("leased, kept: target-s-agent-a", out.getvalue())
            removed.clear()
            self.assertEqual(remote.gc_agent_dirs("gcp", 10 * GB, force=True, dry=True), 10 * GB)  # `remote.py gc --dry-run`
            self.assertEqual(removed, [])
            self.assertIn("would remove target-s-agent-b", out.getvalue())

    def test_clean_agent_leaves_a_checkout_with_a_queued_job(self):
        d = Path(tempfile.mkdtemp(prefix="mcr-lease-test-"))
        self.addCleanup(shutil.rmtree, d, True)
        calls = []
        with mock.patch.dict(os.environ, {"MCR_LEASE_DIR": str(d)}), mock.patch.object(remote, "snapname_for_cwd", return_value="s-agent-a"), \
                mock.patch.object(remote, "ssh", lambda *a, **k: calls.append(a) or (0, b"", b"")), \
                mock.patch.object(remote, "disk_line", return_value=""), redirect_stdout(io.StringIO()) as out:
            pre = vm_disk.Lease("s-agent-a", "preland", None, d, beat_s=3600)  # preland's own lease does not stop its clean-agent
            self.addCleanup(pre.release)
            self.assertEqual(remote.cmd_clean_agent(mock.Mock(vm="gcp")), 0)
            self.assertEqual(len(calls), 1)
            job = vm_disk.Lease("s-agent-a", "test", "gcp", d, beat_s=3600)
            self.addCleanup(job.release)
            self.assertEqual(remote.cmd_clean_agent(mock.Mock(vm="gcp")), 0)
            self.assertEqual(len(calls), 1)
            self.assertIn("hold a lease (test): nothing removed", out.getvalue())


class Admission(unittest.TestCase):
    """resolve_vm with the budget: the floor, the growth of the leased checkouts, the wait."""

    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="mcr-adm-"))
        self.addCleanup(shutil.rmtree, self.tmp, True)
        self.leases = self.tmp / "leases"
        self.probe = {"gcp": {"free": 200 * GB, "total": 755 * GB, "goldens": 1120, "dirs": {}, "probe_t": 0}}
        ps = [mock.patch.dict(os.environ, {"MCR_LEASE_DIR": str(self.leases)}),
              mock.patch.object(remote, "PROBE_FILE", self.tmp / "probe.json"),
              mock.patch.object(remote, "AUTO_VMS", ("gcp",)),
              mock.patch.object(remote, "GOLDENS_VMS", ("gcp",)),
              mock.patch.object(remote, "probe_vm", lambda vm, now: (dict(self.probe[vm], probe_t=now) if self.probe.get(vm) else None)),
              mock.patch.object(remote, "gc_agent_dirs", lambda vm, free, root=None: free)]
        for p in ps:
            p.start()
            self.addCleanup(p.stop)

    def resolve(self, name, **kw):
        with redirect_stdout(io.StringIO()) as out:
            try:
                return remote.resolve_vm("auto", name, "test", 10, True, False, True, **kw), out.getvalue()
            except remote.NoRoom:
                return None, out.getvalue()

    def lease(self, name, vm):
        l = vm_disk.Lease(name, "test", vm, self.leases, beat_s=3600)
        self.addCleanup(l.release)
        return l

    def test_floor_counts(self):
        self.probe["gcp"]["free"] = (remote.new_target_need("test") // GB + remote.vm_floor_gb("gcp") + 1) * GB
        self.assertEqual(self.resolve("s-agent-n")[0], "gcp")
        self.probe["gcp"]["free"] -= 2 * GB
        self.assertIsNone(self.resolve("s-agent-n")[0])

    def test_running_jobs_growth_is_held_back(self):
        # two checkouts run tests in 20 GB dirs that will reach about 100 GB (1.3 x the biggest dir there, 80 GB)
        self.probe["gcp"]["dirs"] = {"target-s-agent-a": 20 * GB, "target-s-agent-b": 20 * GB, "target-s-agent-big": 80 * GB}
        full = remote.new_target_gb("test", self.probe["gcp"]["dirs"])
        self.assertEqual(full, 104)
        self.probe["gcp"]["free"] = 300 * GB
        self.assertEqual(self.resolve("s-agent-n")[0], "gcp")  # nobody runs: 300 - 40 >= 104 + 5
        self.lease("s-agent-a", "gcp"), self.lease("s-agent-b", "gcp")
        self.assertIsNone(self.resolve("s-agent-n")[0])  # 300 - 40 - 2 x 84 = 92 < 109
        self.assertEqual(self.resolve("s-agent-a")[0], "gcp")  # a's own job: only b's growth counts against it
        self.lease("s-agent-big", "ibm")  # a lease on another VM holds nothing back here
        self.assertIsNone(self.resolve("s-agent-n")[0])

    def test_reusing_job_no_longer_starts_on_ten_gb(self):
        self.probe["gcp"]["dirs"] = {"target-s-agent-a": 20 * GB, "target-s-agent-big": 80 * GB}
        self.probe["gcp"]["free"] = (40 + 29) * GB  # the floor + less than REUSE_MAX_GB of its growth
        self.assertIsNone(self.resolve("s-agent-a")[0])
        self.probe["gcp"]["free"] = (40 + 31) * GB
        self.assertEqual(self.resolve("s-agent-a")[0], "gcp")

    def test_a_preland_lease_commits_nothing(self):
        self.probe["gcp"]["dirs"] = {"target-s-agent-a": 20 * GB}
        self.probe["gcp"]["free"] = 100 * GB
        before = self.resolve("s-agent-n")[0]
        l = vm_disk.Lease("s-agent-a", "preland", None, self.leases, beat_s=3600)
        self.addCleanup(l.release)
        self.assertEqual(self.resolve("s-agent-n")[0], before)

    def test_waits_for_room_then_starts(self):
        self.probe["gcp"]["free"] = 50 * GB
        naps = []

        def nap(s):
            naps.append(s)
            if len(naps) == 2:
                self.probe["gcp"]["free"] = 300 * GB  # another agent's job ended and the GC ran

        with mock.patch.object(remote.time, "sleep", nap):
            vm, out = self.resolve("s-agent-n")  # a dry run never waits
            self.assertIsNone(vm)
            self.assertEqual(naps, [])
            with redirect_stdout(io.StringIO()) as o2:
                got = remote.resolve_vm("auto", "s-agent-n", "test", 10, True, False, False, wait_s=3600)
        self.assertEqual(got, "gcp")
        self.assertEqual(len(naps), 2)
        self.assertEqual(o2.getvalue().count("no room yet: waiting"), 1)  # one line, not one per poll

    def test_wait_ends_with_the_refusal(self):
        self.probe["gcp"]["free"] = 50 * GB
        clock = [1000.0]
        with mock.patch.object(remote.time, "sleep", lambda s: clock.__setitem__(0, clock[0] + s)), \
                mock.patch.object(remote.time, "time", lambda: clock[0]), redirect_stdout(io.StringIO()):
            with self.assertRaises(remote.NoRoom):
                remote.resolve_vm("auto", "s-agent-n", "test", 10, True, False, False, wait_s=400)
        self.assertGreaterEqual(clock[0], 1400.0)

    def test_dead_vm_does_not_wait(self):
        self.probe["gcp"] = None
        with mock.patch.object(remote.time, "sleep", lambda s: self.fail("waited")), redirect_stdout(io.StringIO()),                 mock.patch.object(remote, "disk_guard"):  # no real ssh to the named VM (gcp is shut down: its ssh retries slept)
            with self.assertRaises(SystemExit):
                remote.resolve_vm("gcp", "s-agent-n", "test", 10, True, False, False, wait_s=3600)


def load_tests(loader, tests, ignore):
    tests.addTests(doctest.DocTestSuite(vm_disk))
    return tests


if __name__ == "__main__":
    unittest.main()
