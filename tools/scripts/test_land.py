#!/usr/bin/env python3
"""Unit tests for land.py: a temporary git repo (with a bare "origin"); the external steps (clean_worktrees, ssh, verify,
screens) are stubbed, so nothing here touches the real repo, a VM or the GPU.

Run: python -I tools/scripts/test_land.py
"""
import re
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import land  # noqa: E402

ENV = {"GIT_AUTHOR_NAME": "t", "GIT_AUTHOR_EMAIL": "t@t", "GIT_COMMITTER_NAME": "t", "GIT_COMMITTER_EMAIL": "t@t"}


def git(cwd, *a):
    import os
    p = subprocess.run(["git", *a], cwd=cwd, capture_output=True, text=True, env={**os.environ, **ENV})
    if p.returncode != 0:
        raise RuntimeError(f"git {a}: {p.stderr}")
    return p.stdout.strip()


class Repo(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)  # registered first, so it runs after every ctx.close()
        t = Path(self.tmp.name)
        self.root, self.reports = t / "main", t / "reports"
        origin = t / "origin.git"
        subprocess.run(["git", "init", "-q", "--bare", str(origin)], check=True)
        self.root.mkdir()
        git(self.root, "init", "-q", "-b", "main")
        git(self.root, "remote", "add", "origin", str(origin))
        self.write("a.txt", "base\n")
        self.write("docs/decisions/pending/README.md", "# readme\n")
        git(self.root, "add", "-A")
        git(self.root, "commit", "-q", "-m", "base")
        git(self.root, "push", "-q", "origin", "main")
        self.calls = []
        self.hooks = {n: self.stub(n) for n in ("clean-worktrees", "vm-disk", "verify", "screens")}

    def stub(self, name):
        def f(c):
            self.calls.append(name)
            if name == "verify":
                c.verify_note = "verify OK"
            if name == "screens":
                c.screens_note = "screens OK 7/7"
        return f

    def write(self, rel, text):
        p = self.root / rel
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(text, encoding="utf-8")

    def branch(self, name, files, subject="feat: thing"):
        git(self.root, "checkout", "-q", "-b", name, "main")
        for rel, text in files.items():
            self.write(rel, text)
        git(self.root, "add", "-A")
        git(self.root, "commit", "-q", "-m", subject)
        git(self.root, "checkout", "-q", "main")

    def land(self, *argv, hooks=None):
        import os
        old = {k: os.environ.get(k) for k in ENV}
        os.environ.update(ENV)
        try:
            return land.run(list(argv), root=self.root, report_dir=self.reports, hooks=hooks or self.hooks)
        finally:
            for k, v in old.items():
                if v is None:
                    os.environ.pop(k, None)


class LandTests(Repo):
    def test_merge_rename_and_final_line(self):
        self.branch("worktree-agent-abc", {"b.txt": "b\n", "docs/decisions/pending/worktree-agent-abc.md":
                                           "## D-pending: Fix The Moo, Cow & Co!\n\nbody\n"}, "fix: moo")
        line, rc = self.land("worktree-agent-abc")
        self.assertEqual(rc, 0, line)
        self.assertRegex(line, r"^LANDED [0-9a-f]{7,}: 1 branch\(es\), verify OK, screens OK 7/7, pushed$")
        self.assertEqual(self.calls, ["clean-worktrees", "vm-disk", "verify", "screens"])
        log = git(self.root, "log", "--format=%s", "-3")
        self.assertEqual(log.splitlines()[0], "docs: rename pending decision fix-the-moo-cow-co")
        self.assertEqual(log.splitlines()[1], "Merge worktree-agent-abc: fix: moo")
        body = git(self.root, "log", "-2", "--format=%B")
        self.assertIn(land.TRAILER, body)
        self.assertEqual(len(git(self.root, "log", "-1", "--format=%P").split()), 1)
        self.assertEqual(len(git(self.root, "log", "-1", "--format=%P", "HEAD~1").split()), 2)  # --no-ff
        self.assertTrue((self.root / "docs/decisions/pending/fix-the-moo-cow-co.md").is_file())
        self.assertFalse((self.root / "docs/decisions/pending/worktree-agent-abc.md").exists())
        self.assertEqual(git(self.root, "rev-parse", "HEAD"), git(self.root, "rev-parse", "origin/main"))
        self.assertTrue(list(self.reports.glob("land-*.log")))

    def test_last_non_merge_subject_and_two_branches(self):
        self.branch("one", {"1.txt": "1\n"}, "feat: one")
        self.branch("two", {"2.txt": "2\n"}, "feat: two")
        git(self.root, "checkout", "-q", "two")
        git(self.root, "merge", "-q", "--no-ff", "-m", "Merge main noise", "main")
        git(self.root, "checkout", "-q", "main")
        line, rc = self.land("one", "two", "--no-push")
        self.assertEqual(rc, 0, line)
        self.assertTrue(line.endswith("2 branch(es), verify OK, screens OK 7/7, not pushed"), line)
        subjects = git(self.root, "log", "--format=%s", "-2").splitlines()
        self.assertEqual(subjects, ["Merge two: feat: two", "Merge one: feat: one"])
        self.assertNotEqual(git(self.root, "rev-parse", "HEAD"), git(self.root, "rev-parse", "origin/main"))

    def test_flags_skip_steps(self):
        self.branch("x", {"x.txt": "x\n"})
        line, rc = self.land("x", "--no-verify", "--no-screens", "--no-push")
        self.assertEqual(rc, 0, line)
        self.assertEqual(self.calls, ["clean-worktrees"])
        self.assertTrue(line.endswith("1 branch(es), verify skipped, screens skipped, not pushed"), line)

    def test_no_branch_verifies_and_pushes_main(self):
        self.write("a.txt", "changed\n")
        git(self.root, "commit", "-q", "-am", "local")
        line, rc = self.land()
        self.assertEqual(rc, 0, line)
        self.assertEqual(self.calls, ["vm-disk", "verify", "screens"])
        self.assertRegex(line, r"^LANDED [0-9a-f]+: 0 branch\(es\), verify OK, screens OK 7/7, pushed$")
        self.assertEqual(git(self.root, "rev-parse", "HEAD"), git(self.root, "rev-parse", "origin/main"))

    def test_conflict_aborts_and_names_files(self):
        self.branch("c1", {"a.txt": "one\n"})
        self.write("a.txt", "two\n")
        git(self.root, "commit", "-q", "-am", "main change")
        line, rc = self.land("c1")
        self.assertEqual(rc, 1)
        self.assertRegex(line, r"^LAND FAILED at merge: conflict merging c1 in: a\.txt \(merge aborted\) \(log .*land-.*\.log\)$")
        self.assertEqual(git(self.root, "status", "--porcelain", "--untracked-files=no"), "")
        self.assertFalse((self.root / ".git" / "MERGE_HEAD").exists())
        self.assertEqual(self.calls, [])

    def test_first_branch_stays_merged_when_second_conflicts(self):
        self.branch("ok", {"ok.txt": "ok\n"})
        self.branch("bad", {"a.txt": "bad\n"})
        self.write("a.txt", "main\n")
        git(self.root, "commit", "-q", "-am", "main change")
        line, rc = self.land("ok", "bad")
        self.assertEqual(rc, 1)
        self.assertIn("conflict merging bad in: a.txt", line)
        self.assertTrue((self.root / "ok.txt").is_file())

    def test_preconditions(self):
        self.branch("b", {"b.txt": "b\n"})
        line, rc = self.land("nope")
        self.assertIn("LAND FAILED at preconditions: branch nope does not exist", line)
        git(self.root, "branch", "empty", "main")
        line, rc = self.land("empty")
        self.assertIn("branch empty has no commits that are not on main", line)
        self.write("a.txt", "dirty\n")
        line, rc = self.land("b")
        self.assertIn("working tree not clean: a.txt", line)
        git(self.root, "checkout", "-q", "--", "a.txt")
        (self.root / "untracked.txt").write_text("u")  # untracked files are fine
        line, rc = self.land("b", "--no-verify", "--no-screens", "--no-push")
        self.assertEqual(rc, 0, line)
        git(self.root, "checkout", "-q", "-b", "other")
        line, rc = self.land()
        self.assertIn("on branch 'other', not main", line)
        self.assertEqual(rc, 1)

    def test_linked_worktree_is_refused(self):
        wt = Path(self.tmp.name) / "linked"
        git(self.root, "worktree", "add", "-q", "-b", "wtb", str(wt), "main")
        import os
        os.environ.update(ENV)
        line, rc = land.run([], root=wt, report_dir=self.reports, hooks=self.hooks)
        self.assertIn("LAND FAILED at preconditions: not the main checkout", line)

    def test_step_failure_stops_and_names_step(self):
        self.branch("b", {"b.txt": "b\n"})

        def bad(c):
            raise land.Fail("verify", "VERIFY FAILED abc in 3s (remote gcp)")
        line, rc = self.land("b", hooks={**self.hooks, "verify": bad})
        self.assertEqual(rc, 1)
        self.assertRegex(line, r"^LAND FAILED at verify: VERIFY FAILED abc in 3s \(remote gcp\) \(log .*\)$")
        self.assertNotIn("screens", self.calls)
        self.assertNotEqual(git(self.root, "rev-parse", "HEAD"), git(self.root, "rev-parse", "origin/main"))

    def test_dry_run_changes_nothing(self):
        self.branch("d", {"d.txt": "d\n"})
        head = git(self.root, "rev-parse", "HEAD")
        line, rc = self.land("d", "--dry-run", "--no-push")
        self.assertEqual(rc, 0, line)
        self.assertTrue(line.startswith("LAND DRY-RUN: 1 branch(es); would run: merge d, clean-worktrees, vm-disk, verify, screens"), line)
        self.assertEqual(git(self.root, "rev-parse", "HEAD"), head)
        self.assertEqual(self.calls, [])


class StepTests(Repo):
    """The real screens / verify steps with a fake command runner."""

    def ctx(self, *argv):
        c = land.Ctx(land.parse_args(list(argv)), self.root, self.reports)
        c.pre_head = git(self.root, "rev-parse", "HEAD")
        self.addCleanup(c.close)
        return c

    def fake_run(self, c, script):
        seen = []
        real = c.run

        def run(cmd, env=None, cwd=None, check=None):
            if cmd[0] == "git":
                return real(cmd, env, cwd, check)
            seen.append((cmd[3:], dict(env or {})))
            return script(cmd, env or {}, len(seen))
        c.run = run
        return seen

    def touch(self, rel):
        self.write(rel, "x\n")
        git(self.root, "add", "-A")
        git(self.root, "commit", "-q", "-m", "touch")

    def test_screens_not_needed_for_unrelated_diff(self):
        self.touch("docs/x.md")
        c = self.ctx()
        seen = self.fake_run(c, lambda *a: (0, "SCREENS OK 1/1"))
        land.step_screens(c)
        self.assertEqual(seen, [])
        self.assertEqual(c.screens_note, "screens not needed")

    def test_screens_two_passes_with_env(self):
        self.touch("crates/client/src/x.rs")
        c = self.ctx()
        seen = self.fake_run(c, lambda *a: (0, "noise\nSCREENS OK 140/140"))
        land.step_screens(c)
        self.assertEqual(len(seen), 2)
        self.assertEqual(seen[0][1], {"MC_NO_FOCUS": "1"})
        self.assertEqual(seen[1][1], {"MC_NO_FOCUS": "1", "MCR_CLIENT_FEATURES": "perf-layer"})
        self.assertEqual(c.screens_note, "screens OK 140/140")

    def test_screens_flaky_rerun_passes(self):
        self.touch("tools/screens/scenes/y.txt")
        c = self.ctx()

        def script(cmd, env, n):
            if n == 1:
                return 1, "SCREENS FAILED 2 of 140: fog_a, tree_b"
            if n == 2:
                self.assertEqual(cmd[-2:], ["fog_a", "tree_b"])
                return 0, "SCREENS OK 2/2"
            return 0, "SCREENS OK 140/140"
        seen = self.fake_run(c, script)
        land.step_screens(c)
        self.assertEqual(len(seen), 3)
        self.assertEqual(c.screens_note, "screens OK 140/140 [flaky: fog_a, tree_b]")

    def test_screens_persistent_failure(self):
        self.touch("crates/mc-core/src/z.rs")
        c = self.ctx()
        self.fake_run(c, lambda cmd, env, n: (1, "SCREENS FAILED 1 of 140: fog_a") if n == 1 else (1, "SCREENS FAILED 1 of 1: fog_a"))
        with self.assertRaises(land.Fail) as e:
            land.step_screens(c)
        self.assertEqual(e.exception.step, "screens")
        self.assertIn("fog_a", e.exception.reason)

    def test_screens_crash_without_summary(self):
        self.touch("crates/client/src/x.rs")
        c = self.ctx()
        self.fake_run(c, lambda *a: (1, "error: build failed"))
        with self.assertRaises(land.Fail) as e:
            land.step_screens(c)
        self.assertIn("build failed", e.exception.reason)

    def test_verify_last_line(self):
        c = self.ctx()
        self.fake_run(c, lambda *a: (0, "...\nVERIFY OK abcd1234 in 5s (remote gcp)"))
        land.step_verify(c)
        self.assertEqual(c.verify_note, "verify OK")
        self.fake_run(c, lambda *a: (1, "...\nVERIFY FAILED abcd1234 in 5s (remote gcp)"))
        with self.assertRaises(land.Fail) as e:
            land.step_verify(c)
        self.assertIn("VERIFY FAILED", e.exception.reason)

    def test_vm_disk_cleans_only_when_low(self):
        import remote
        calls = []
        free = iter([10, 50])

        def ssh(vm, cmd, stdin=None, check=True, retries=3):
            calls.append((vm, cmd, stdin))
            if cmd.startswith("df"):
                return 0, f"{next(free)}G\n".encode(), b""
            return 0, b"removed x\n", b""
        real_ssh, real_clean = remote.ssh, remote.cmd_clean
        remote.ssh = ssh
        remote.cmd_clean = lambda a: calls.append(("clean", a.vm, None))
        try:
            c = self.ctx("--vm", "oracle")
            land.step_vm_disk(c)
            self.assertEqual([x[0] for x in calls], ["oracle", "oracle", "clean", "oracle"])
            self.assertIn("LIVE=", calls[1][1])
            self.assertIn("target-s-agent-", calls[1][2].decode())
            calls.clear()
            free = iter([100])
            land.step_vm_disk(c)
            self.assertEqual(len(calls), 1)
            calls.clear()
            free = iter([5, 9])
            with self.assertRaises(land.Fail) as e:
                land.step_vm_disk(c)
            self.assertIn("9 GB", e.exception.reason)
        finally:
            remote.ssh, remote.cmd_clean = real_ssh, real_clean


class HelperTests(unittest.TestCase):
    def test_slugify(self):
        self.assertEqual(land.slugify("## D-pending: Fix The Moo, Cow & Co!"), "fix-the-moo-cow-co")
        self.assertEqual(land.slugify("# Perf  NV-day (round 2)"), "perf-nv-day-round-2")
        self.assertEqual(land.slugify("##"), "")

    def test_parse_screens(self):
        self.assertEqual(land.parse_screens("SCREENS OK 140/140"), (True, 140, []))
        self.assertEqual(land.parse_screens("SCREENS FAILED 2 of 9: a, b"), (False, 9, ["a", "b"]))
        self.assertEqual(land.parse_screens("boom"), (False, 0, []))

    def test_final_line_failed_format(self):
        self.assertTrue(re.match(r"LAND FAILED at x: y \(log", "LAND FAILED at x: y (log z)"))


if __name__ == "__main__":
    unittest.main()
