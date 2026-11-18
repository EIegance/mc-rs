#!/usr/bin/env python3
"""Tests for the land.py additions (QUEUE HZW-3 + HZW-2): trial merges, bisect of a failed check, auto-bisect of a failed
--full gate, the watchdog, and remote.py's job watchdog. Fake git repos in temp dirs; the VM, preland, verify and screens are
stubbed (hooks), so nothing here touches a VM, the GPU or the real repo.

Run: python -I tools/scripts/test_land_trial.py
"""
import os
import subprocess
import sys
import time
import unittest
import unittest.mock as mock
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import land  # noqa: E402
import remote  # noqa: E402
from test_land import ENV, Repo, git  # noqa: E402


class Trial(Repo):
    def test_solo_conflict_is_left_out_and_named(self):
        self.branch("ok", {"ok.txt": "ok\n"})
        self.branch("bad", {"a.txt": "bad\n"})
        self.write("a.txt", "main\n")
        git(self.root, "commit", "-q", "-am", "main change")
        line, rc = self.land("ok", "bad", "--no-push")
        self.assertEqual(rc, 0, line)
        self.assertIn("1 branch(es)", line)
        self.assertIn("NOT LANDED 1: bad (conflicts with main in a.txt)", line)
        self.assertTrue((self.root / "ok.txt").is_file())
        self.assertEqual((self.root / "a.txt").read_text(), "main\n")
        self.assertFalse((self.root / ".git" / "MERGE_HEAD").exists())
        self.assertEqual(git(self.root, "status", "--porcelain", "--untracked-files=no"), "")

    def test_pair_conflict_names_the_partner(self):
        self.branch("A", {"x.txt": "from A\n"})
        self.branch("B", {"x.txt": "from B\n"})  # conflicts with A only together
        self.branch("C", {"c.txt": "c\n"})
        head = git(self.root, "rev-parse", "HEAD")
        line, rc = self.land("A", "B", "C")
        self.assertEqual(rc, 0, line)
        self.assertIn("2 branch(es)", line)
        self.assertIn("NOT LANDED 1: B (conflicts with A in x.txt)", line)
        self.assertEqual((self.root / "x.txt").read_text(), "from A\n")
        self.assertTrue((self.root / "c.txt").is_file())
        self.assertEqual(git(self.root, "rev-parse", "HEAD"), git(self.root, "rev-parse", "origin/main"))
        self.assertNotEqual(head, git(self.root, "rev-parse", "HEAD"))
        log = next(self.reports.glob("land-*.log")).read_text(encoding="utf-8")
        self.assertIn("trial: A + B conflict together in x.txt", log)

    def test_trial_does_not_touch_the_working_tree(self):
        self.branch("A", {"x.txt": "from A\n"})
        self.branch("B", {"x.txt": "from B\n"})
        c = land.Ctx(land.parse_args(["A", "B"]), self.root, self.reports, self.hooks)
        self.addCleanup(c.close)
        os.environ.update(ENV)
        c.pre_head = git(self.root, "rev-parse", "HEAD")
        head, refs = c.pre_head, git(self.root, "for-each-ref")
        accepted, skipped = land.trial_plan(c, ["A", "B"])
        self.assertEqual(accepted, ["A"])
        self.assertEqual(skipped[0][0], "B")
        self.assertEqual(git(self.root, "rev-parse", "HEAD"), head)
        self.assertEqual(git(self.root, "for-each-ref"), refs)
        self.assertFalse((self.root / "x.txt").exists())

    def test_nothing_merges_cleanly_fails_the_land(self):
        self.branch("p", {"a.txt": "p\n"})
        self.branch("q", {"a.txt": "q\n"})
        self.write("a.txt", "main\n")
        git(self.root, "commit", "-q", "-am", "main change")
        line, rc = self.land("p", "q")
        self.assertEqual(rc, 1)
        self.assertIn("LAND FAILED at merge: no branch merges cleanly: p conflicts with main in a.txt; q conflicts", line)

    def test_conflict_only_in_generated_files_still_merges(self):
        self.branch("g1", {"docs/NOT_PORTED.md": "one\n"})
        self.branch("g2", {"docs/NOT_PORTED.md": "two\n"})
        self.regen_text = "regenerated\n"
        line, rc = self.land("g1", "g2", "--no-push")
        self.assertEqual(rc, 0, line)
        self.assertIn("2 branch(es)", line)
        self.assertNotIn("NOT LANDED", line)

    def test_unavailable_merge_tree_falls_back_to_the_ordered_merge(self):
        self.branch("a1", {"1.txt": "1\n"})
        self.branch("a2", {"2.txt": "2\n"})
        with mock.patch.object(land, "merge_tree", lambda c, base, other: ("error", None, [])):
            line, rc = self.land("a1", "a2", "--no-push")
        self.assertEqual(rc, 0, line)
        self.assertIn("2 branch(es)", line)


class BisectCheck(Repo):
    def check_when(self, bad):
        """A check hook that fails when bad(root) is true; counts its runs in self.checks."""
        self.checks = []

        def f(c):
            self.calls.append("check")
            self.checks.append(list(c.merged))
            if bad(c.root):
                raise land.Fail("check", "PRELAND FAILED: boom")
            c.verify_note = "check OK"
        return {**self.hooks, "check": f}

    def test_one_bad_branch_does_not_block_the_rest(self):
        for i in (1, 2, 3, 4):
            self.branch(f"b{i}", {f"f{i}.txt": "x\n"})
        git(self.root, "checkout", "-q", "b3")
        self.write("bad.txt", "bad\n")
        git(self.root, "add", "-A")
        git(self.root, "commit", "-q", "-m", "bad")
        git(self.root, "checkout", "-q", "main")
        line, rc = self.land("b1", "b2", "b3", "b4", hooks=self.check_when(lambda r: (r / "bad.txt").exists()))
        self.assertEqual(rc, 0, line)
        self.assertIn("3 branch(es), check OK (bisected)", line)
        self.assertIn("NOT LANDED 1: b3 (check failed: PRELAND FAILED: boom)", line)
        self.assertFalse((self.root / "bad.txt").exists())
        for i in (1, 2, 4):
            self.assertTrue((self.root / f"f{i}.txt").is_file())
        self.assertEqual(git(self.root, "rev-parse", "HEAD"), git(self.root, "rev-parse", "origin/main"))
        self.assertEqual(git(self.root, "status", "--porcelain", "--untracked-files=no"), "")
        # one check for the whole set, then the halves: [b1 b2] ok, [b3] bad, [b4] ok
        self.assertEqual(self.checks, [["b1", "b2", "b3", "b4"], ["b1", "b2"], ["b1", "b2", "b3"], ["b1", "b2", "b4"]])
        # worktrees are cleaned after the check, once, and only the landed ones are merged (b3 stays unmerged)
        self.assertEqual(self.calls.count("clean-worktrees"), 1)
        self.assertLess(self.calls.index("check"), self.calls.index("clean-worktrees"))
        self.assertNotIn("b3", git(self.root, "branch", "--merged", "main"))

    def test_an_interaction_failure_names_the_second_branch(self):
        self.branch("b1", {"f1.txt": "1\n"})
        self.branch("b2", {"p.txt": "p\n"})
        self.branch("b3", {"q.txt": "q\n"})
        line, rc = self.land("b1", "b2", "b3", hooks=self.check_when(lambda r: (r / "p.txt").exists() and (r / "q.txt").exists()))
        self.assertEqual(rc, 0, line)
        self.assertIn("2 branch(es)", line)
        self.assertIn("NOT LANDED 1: b3", line)
        self.assertTrue((self.root / "p.txt").is_file())
        self.assertFalse((self.root / "q.txt").exists())

    def test_every_branch_failing_fails_the_land(self):
        self.branch("b1", {"f1.txt": "1\n"})
        self.branch("b2", {"f2.txt": "2\n"})
        head = git(self.root, "rev-parse", "HEAD")
        line, rc = self.land("b1", "b2", "--no-push", hooks=self.check_when(lambda r: True))
        self.assertEqual(rc, 1)
        self.assertIn("LAND FAILED at check: every branch fails the check: b1 (PRELAND FAILED: boom); b2", line)
        self.assertEqual(git(self.root, "rev-parse", "HEAD"), head)  # main is back where it was

    def test_no_bisect_fails_as_before(self):
        self.branch("b1", {"f1.txt": "1\n"})
        self.branch("b2", {"f2.txt": "2\n"})
        line, rc = self.land("b1", "b2", "--no-push", "--no-bisect", hooks=self.check_when(lambda r: True))
        self.assertEqual(rc, 1)
        self.assertIn("LAND FAILED at check: PRELAND FAILED: boom", line)
        self.assertTrue((self.root / "f1.txt").is_file() and (self.root / "f2.txt").is_file())

    def test_a_single_branch_check_failure_is_not_bisected(self):
        self.branch("b1", {"f1.txt": "1\n"})
        line, rc = self.land("b1", "--no-push", hooks=self.check_when(lambda r: True))
        self.assertEqual(rc, 1)
        self.assertIn("LAND FAILED at check: PRELAND FAILED: boom", line)
        self.assertEqual(len(self.checks), 1)

    def test_a_passing_set_is_checked_once(self):
        self.branch("b1", {"f1.txt": "1\n"})
        self.branch("b2", {"f2.txt": "2\n"})
        line, rc = self.land("b1", "b2", "--no-push", hooks=self.check_when(lambda r: False))
        self.assertEqual(rc, 0, line)
        self.assertEqual(len(self.checks), 1)
        self.assertIn("check OK,", line)
        self.assertEqual(self.calls, ["promote-vm", "vm-target", "check", "clean-worktrees"])


class AutoBisect(Repo):
    def history(self, n, bad_at):
        """n commits on main after the base; commit `bad_at` (1-based) adds bad.txt. Returns the shas (oldest first)."""
        shas = []
        for i in range(1, n + 1):
            self.write(f"c{i}.txt", "x\n")
            if i == bad_at:
                self.write("bad.txt", "bad\n")
            git(self.root, "add", "-A")
            git(self.root, "commit", "-q", "-m", f"change {i}")
            shas.append(git(self.root, "rev-parse", "HEAD"))
        git(self.root, "push", "-q", "origin", "main")
        return shas

    def green(self, rev):
        self.reports.mkdir(parents=True, exist_ok=True)
        (self.reports / land.LAST_GREEN).write_text(rev + "\n")

    def hooks_failing(self, tests=(), scenes=()):
        probes = []

        def verify(c):
            c.failed_tests, c.failed_scenes = list(tests), list(scenes)
            raise land.Fail("verify", "VERIFY FAILED abc in 3s")

        def bisect_run(c, sha, t, s):
            probes.append(sha)
            return self._has_bad(sha)
        self.probes = probes
        return {**self.hooks, "verify": verify, "bisect-run": bisect_run}

    def _has_bad(self, sha):
        return subprocess.run(["git", "cat-file", "-e", f"{sha}:bad.txt"], cwd=self.root, capture_output=True).returncode == 0

    def test_names_the_first_bad_commit_with_log_n_probes(self):
        shas = self.history(8, bad_at=5)
        self.green(git(self.root, "rev-parse", "HEAD~8") + "\n")
        line, rc = self.land("--full", hooks=self.hooks_failing(tests=[("release", "mc-core/x::t")]))
        self.assertEqual(rc, 1)
        self.assertIn("LAND FAILED at verify: VERIFY FAILED abc in 3s (auto-bisect: first bad commit", line)
        self.assertIn("change 5; mc-core/x::t fail from it on", line)
        self.assertIn("3 probe(s)", line)
        self.assertLessEqual(len(self.probes), 3)
        self.assertEqual(git(self.root, "rev-parse", "--abbrev-ref", "HEAD"), "main")
        self.assertEqual(shas[4], git(self.root, "rev-parse", f"HEAD~3"))

    def test_scenes_are_named_too_and_the_first_commit_can_be_the_culprit(self):
        self.history(3, bad_at=1)
        self.green(git(self.root, "rev-parse", "HEAD~3") + "\n")

        def screens(c):
            c.failed_scenes = ["menu_main"]
            raise land.Fail("screens", "screens (perf-layer): menu_main differ")
        hooks = {**self.hooks_failing(), "verify": self.hooks["verify"], "screens": screens}
        line, rc = self.land("--full", hooks=hooks)
        self.assertEqual(rc, 1)
        self.assertIn("first bad commit", line)
        self.assertIn("change 1; menu_main fail from it on", line)

    def test_no_record_or_nothing_to_rerun_is_said(self):
        self.history(2, bad_at=1)
        line, rc = self.land("--full", hooks=self.hooks_failing(tests=[("release", "t")]))
        self.assertIn("auto-bisect skipped: no last green full gate recorded", line)
        self.green(git(self.root, "rev-parse", "HEAD~2") + "\n")
        line, rc = self.land("--full", hooks=self.hooks_failing())
        self.assertIn("auto-bisect skipped: the failure names no test or scene", line)
        self.green("0" * 40 + "\n")
        line, rc = self.land("--full", hooks=self.hooks_failing(tests=[("release", "t")]))
        self.assertIn("is not an ancestor of HEAD", line)

    def test_a_crash_in_the_probe_is_reported_not_raised(self):
        self.history(3, bad_at=2)
        self.green(git(self.root, "rev-parse", "HEAD~3") + "\n")
        hooks = self.hooks_failing(tests=[("release", "t")])

        def boom(c, sha, t, s):
            raise RuntimeError("vm gone")
        line, rc = self.land("--full", hooks={**hooks, "bisect-run": boom})
        self.assertEqual(rc, 1)
        self.assertIn("(auto-bisect failed: vm gone)", line)
        self.assertEqual(git(self.root, "rev-parse", "--abbrev-ref", "HEAD"), "main")

    def test_a_green_full_land_records_the_commit(self):
        self.branch("b", {"b.txt": "b\n"})
        line, rc = self.land("b", "--full")
        self.assertEqual(rc, 0, line)
        self.assertEqual((self.reports / land.LAST_GREEN).read_text().strip(), git(self.root, "rev-parse", "HEAD"))

    def test_a_partial_gate_does_not_record(self):
        self.branch("b", {"b.txt": "b\n"})
        line, rc = self.land("b", "--full", "--no-screens")
        self.assertEqual(rc, 0, line)
        self.assertFalse((self.reports / land.LAST_GREEN).exists())
        line, rc = self.land("--no-push")  # a fast land does not record either
        self.assertFalse((self.reports / land.LAST_GREEN).exists())

    def test_rerun_failing_checks_out_the_commit_and_returns_to_main(self):
        shas = self.history(2, bad_at=2)
        c = land.Ctx(land.parse_args(["--full", "--vm", "azure"]), self.root, self.reports, self.hooks)
        self.addCleanup(c.close)
        seen = []
        real = c.run

        def run(cmd, env=None, cwd=None, check=None, timeout=None):
            if cmd[0] == "git":
                return real(cmd, env, cwd, check)
            seen.append((cmd, git(self.root, "rev-parse", "HEAD"), git(self.root, "rev-parse", "--abbrev-ref", "HEAD")))
            return (1, "failed") if len(seen) == 1 else (0, "SCREENS OK 1/1")
        c.run = run
        self.assertTrue(land.rerun_failing(c, shas[0], [("release", "mc-core/x::t"), ("release", "y::u")], ["menu"]))
        self.assertEqual(seen[0][1:], (shas[0], "HEAD"))
        cmd = [str(x) for x in seen[0][0]]
        self.assertEqual(cmd[3:], ["test", "--vm", "azure", "--", "--profile", "release", "-k", "mc-core/x::t", "-k", "y::u"])
        self.assertEqual(git(self.root, "rev-parse", "--abbrev-ref", "HEAD"), "main")
        seen.clear()
        c.args.local = True  # no cross build in this check (its own test: test_land_screens / test_land)
        seen.clear()
        c.run = lambda cmd, env=None, cwd=None, check=None, timeout=None: (0, "SCREENS OK 1/1") if cmd[0] != "git" else real(cmd, env, cwd, check)
        self.assertFalse(land.rerun_failing(c, shas[0], [], ["menu"]))
        self.assertEqual(git(self.root, "rev-parse", "--abbrev-ref", "HEAD"), "main")


PY = sys.executable


class Watchdog(Repo):
    def setUp(self):
        super().setUp()
        # hermetic: a coordinator's MCR_LAND_<STEP>_TIMEOUT_S (e.g. a long check timeout for a busy VM) must not leak in
        p = mock.patch.dict(os.environ)
        p.start()
        self.addCleanup(p.stop)
        for k in [k for k in os.environ if k.startswith("MCR_LAND_") and k.endswith("_TIMEOUT_S")]:
            del os.environ[k]

    def ctx(self, hooks=None):
        c = land.Ctx(land.parse_args(["--full"]), self.root, self.reports, hooks or {})
        self.addCleanup(c.close)
        return c

    def hung(self, announce=True):
        code = ("import sys,time\n" + ("print('[remote] azure job verify-1-ab (abc)', flush=True)\n" if announce else "") +
                "print('streaming', flush=True)\ntime.sleep(60)\n")
        return [PY, "-I", "-c", code]

    def test_finished_vm_job_is_taken_over(self):
        c = self.ctx({"job-result": lambda vm, job: (0, "all tests passed")})
        with mock.patch.dict(os.environ, {"MCR_LAND_VERIFY_TIMEOUT_S": "2"}):
            t0 = time.time()
            rc, out = land.watched(c, "verify", self.hung())
        self.assertLess(time.time() - t0, 30)
        self.assertEqual(rc, 0)
        self.assertEqual(land.last_line(out).split(" (")[0], "VERIFY OK")
        self.assertIn("streaming", out)
        self.assertIn("all tests passed", out)

    def test_failed_vm_job_decides_the_step(self):
        c = self.ctx({"job-result": lambda vm, job: (3, "=== FAILED release a/b::t (log)")})
        with mock.patch.dict(os.environ, {"MCR_LAND_VERIFY_TIMEOUT_S": "2"}):
            rc, out = land.watched(c, "verify", self.hung())
        self.assertEqual(rc, 1)
        self.assertTrue(land.last_line(out).startswith("VERIFY FAILED (watchdog: VM job verify-1-ab exited 3)"))

    def test_running_vm_job_is_a_clear_failure(self):
        c = self.ctx({"job-result": lambda vm, job: (None, "")})
        with mock.patch.dict(os.environ, {"MCR_LAND_VERIFY_TIMEOUT_S": "2"}):
            with self.assertRaises(land.Fail) as cm:
                land.watched(c, "verify", self.hung())
        self.assertEqual(cm.exception.step, "verify")
        self.assertIn("timed out after 0 min; VM job verify-1-ab on azure has no result yet (remote.py attach verify-1-ab --vm azure)",
                      cm.exception.reason)

    def test_no_job_named_is_a_clear_failure(self):
        c = self.ctx({})
        with mock.patch.dict(os.environ, {"MCR_LAND_SCREENS_TIMEOUT_S": "2"}):
            with self.assertRaises(land.Fail) as cm:
                land.watched(c, "screens", self.hung(announce=False))
        self.assertIn("timed out after", cm.exception.reason)

    def test_the_check_finds_its_jobs_in_the_preland_logs(self):
        c = self.ctx({"job-result": lambda vm, job: (0, ""), "job-logs": lambda c, since: "x\n[remote] oracle job test-9-cd (e)\n"})
        with mock.patch.dict(os.environ, {"MCR_LAND_CHECK_TIMEOUT_S": "2"}):
            rc, out = land.watched(c, "check", self.hung(announce=False))
        self.assertEqual(rc, 0)
        self.assertTrue(land.last_line(out).startswith("PRELAND OK (watchdog"))

    def test_a_command_inside_its_limit_is_untouched(self):
        c = self.ctx()
        rc, out = land.watched(c, "verify", [PY, "-I", "-c", "print('VERIFY OK abc')"])
        self.assertEqual((rc, land.last_line(out)), (0, "VERIFY OK abc"))

    def test_step_timeout_env_override_and_default(self):
        self.assertEqual(land.step_timeout("check"), land.STEP_TIMEOUTS["check"])
        with mock.patch.dict(os.environ, {"MCR_LAND_CHECK_TIMEOUT_S": "7"}):
            self.assertEqual(land.step_timeout("check"), 7.0)
        with mock.patch.dict(os.environ, {"MCR_LAND_CHECK_TIMEOUT_S": "junk"}):
            self.assertEqual(land.step_timeout("check"), land.STEP_TIMEOUTS["check"])

    def test_a_hung_check_ends_in_a_final_line(self):
        self.branch("b", {"b.txt": "b\n"})
        calls = []

        def run(self_c, cmd, env=None, cwd=None, check=None, timeout=None):
            if cmd[0] == "git":
                return real_run(self_c, cmd, env, cwd, check)
            calls.append(timeout)
            raise land.StepTimeout("[remote] azure job test-1-aa (x)\n", timeout)
        real_run = land.Ctx.run
        hooks = {**self.hooks, "check": land.step_check, "job-result": lambda vm, job: (None, ""), "job-logs": lambda c, s: ""}
        with mock.patch.object(land.Ctx, "run", run), mock.patch.object(land.preland, "has_stamp", lambda *a: False):
            line, rc = self.land("b", "--no-push", hooks=hooks)
        self.assertEqual(rc, 1)
        self.assertRegex(line, r"^LAND FAILED at check: timed out after 90 min; VM job test-1-aa on azure has no result yet")
        self.assertEqual(calls, [5400.0])

    def test_an_unexpected_exception_is_a_final_line(self):
        self.branch("b", {"b.txt": "b\n"})

        def boom(c):
            raise RuntimeError("kaboom")

        def gone(c):
            raise SystemExit("[remote] ssh died")
        line, rc = self.land("b", "--no-push", hooks={**self.hooks, "check": boom})
        self.assertRegex(line, r"^LAND FAILED at check: unexpected RuntimeError: kaboom \(log ")
        self.assertEqual(rc, 1)
        line, rc = self.land("--no-push", hooks={**self.hooks, "check": gone})
        self.assertRegex(line, r"^LAND FAILED at check: unexpected SystemExit: \[remote\] ssh died")


class RemoteWatchdog(unittest.TestCase):
    def setUp(self):
        for p in (mock.patch.object(remote.time, "sleep", lambda s: None),):
            p.start()
            self.addCleanup(p.stop)

    def test_follow_returns_the_exit_code_of_a_done_job_at_once(self):
        with mock.patch.object(remote, "ssh", lambda *a, **k: (0, b"DONE 0\nlog line\n", b"")):
            self.assertEqual(remote.follow("azure", "j", max_wait=5), 0)
        with mock.patch.object(remote, "ssh", lambda *a, **k: (0, b"DONE 7\n", b"")):
            self.assertEqual(remote.follow("azure", "j", max_wait=5), 7)
        with mock.patch.object(remote, "ssh", lambda *a, **k: (0, b"DONE junk\n", b"")):
            self.assertEqual(remote.follow("azure", "j", max_wait=5), 1)

    def test_follow_gives_up_after_max_wait(self):
        with mock.patch.object(remote, "ssh", lambda *a, **k: (0, b"RUN 1\n", b"")):
            with self.assertRaises(SystemExit) as cm:
                remote.follow("azure", "job-1", max_wait=0)
        self.assertIn("WATCHDOG: job job-1 on azure has no done marker", str(cm.exception))
        self.assertIn("remote.py attach job-1 --vm azure", str(cm.exception))

    def test_follow_gives_up_when_the_vm_never_answers(self):
        with mock.patch.object(remote, "ssh", lambda *a, **k: (255, b"", b"")):
            with self.assertRaises(SystemExit) as cm:
                remote.follow("azure", "job-2", max_wait=0)
        self.assertIn("WATCHDOG: no result of job job-2", str(cm.exception))

    def test_follow_polls_with_a_timeout(self):
        seen = []

        def ssh(*a, **k):
            seen.append(k.get("timeout"))
            return 0, b"DONE 0\n", b""
        with mock.patch.object(remote, "ssh", ssh):
            remote.follow("azure", "j", max_wait=5)
        self.assertEqual(seen, [remote.JOB_POLL_TIMEOUT_S])

    def test_job_result(self):
        with mock.patch.object(remote, "ssh", lambda *a, **k: (0, b"DONE 0\nhello\n", b"")):
            self.assertEqual(remote.job_result("azure", "j"), (0, "hello\n"))
        with mock.patch.object(remote, "ssh", lambda *a, **k: (0, b"RUN 1\ntail\n", b"")):
            self.assertEqual(remote.job_result("azure", "j"), (None, "tail\n"))
        with mock.patch.object(remote, "ssh", lambda *a, **k: (255, b"", b"")):
            self.assertEqual(remote.job_result("azure", "j"), (None, ""))
        with mock.patch.object(remote, "ssh", mock.Mock(side_effect=SystemExit("down"))):
            self.assertEqual(remote.job_result("azure", "j"), (None, ""))

    def test_a_hung_ssh_is_killed_and_counts_as_a_connection_failure(self):
        def hang(*a, **k):
            raise subprocess.TimeoutExpired(a[0], k["timeout"])
        with mock.patch.object(remote.subprocess, "run", hang):
            rc, out, err = remote.ssh("azure", "true", check=False, retries=2, timeout=1)
        self.assertEqual(rc, 255)
        self.assertIn(b"timed out", err)


if __name__ == "__main__":
    unittest.main()
