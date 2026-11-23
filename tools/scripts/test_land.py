#!/usr/bin/env python3
"""Unit tests for land.py: a temporary git repo (with a bare "origin"); the external steps (clean_worktrees, ssh, verify,
screens) are stubbed, so nothing here touches the real repo, a VM or the GPU.

Run: python -I tools/scripts/test_land.py
"""
import os
import re
import subprocess
import sys
import tempfile
import unittest
import unittest.mock as mock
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
        self.write("docs/NOT_PORTED.md", "base\n")
        git(self.root, "add", "-A")
        git(self.root, "commit", "-q", "-m", "base")
        git(self.root, "push", "-q", "origin", "main")
        # the VM answers unless a test says otherwise (the real probe would ssh); MCR_LOCAL must not leak in from the shell
        for patcher in (mock.patch.object(land, "vm_available", lambda vm: True), mock.patch.dict("os.environ", clear=False)):
            patcher.start()
            self.addCleanup(patcher.stop)
        os.environ.pop("MCR_LOCAL", None)
        self.calls = []
        self.regen_text = "base\n"  # what the stubbed np_triage writes
        self.regen_calls = 0
        self.hooks = {n: self.stub(n) for n in ("promote-vm", "clean-worktrees", "vm-disk", "vm-target", "check", "verify",
                                                 "screens", "clean-merged", "clean-verify-targets", "clean-branch-dirs")}
        self.hooks["regen-np"] = self.regen_stub

    def regen_stub(self, c):
        self.regen_calls += 1
        (c.root / "docs/NOT_PORTED.md").write_text(self.regen_text, encoding="utf-8")

    def stub(self, name):
        def f(c):
            # the start / end cleanups of the VMs are not part of the sequence assertions
            if name not in ("clean-merged", "clean-verify-targets", "clean-branch-dirs"):
                self.calls.append(name)
            if name == "verify":
                c.verify_note = "verify OK"
            if name == "check":
                c.verify_note = "check OK"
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
        line, rc = self.land("worktree-agent-abc", "--full")
        self.assertEqual(rc, 0, line)
        self.assertRegex(line, r"^LANDED [0-9a-f]{7,}: 1 branch\(es\), verify OK, screens OK 7/7, pushed$")
        self.assertEqual(self.calls, ["promote-vm", "clean-worktrees", "vm-disk", "verify", "screens"])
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
        line, rc = self.land("one", "two", "--no-push", "--full")
        self.assertEqual(rc, 0, line)
        self.assertTrue(line.endswith("2 branch(es), verify OK, screens OK 7/7, not pushed"), line)
        subjects = git(self.root, "log", "--format=%s", "-2").splitlines()
        self.assertEqual(subjects, ["Merge two: feat: two", "Merge one: feat: one"])
        self.assertNotEqual(git(self.root, "rev-parse", "HEAD"), git(self.root, "rev-parse", "origin/main"))

    def test_flags_skip_steps(self):
        self.branch("x", {"x.txt": "x\n"})
        line, rc = self.land("x", "--no-verify", "--no-screens", "--no-push", "--full")
        self.assertEqual(rc, 0, line)
        self.assertEqual(self.calls, ["promote-vm", "clean-worktrees"])
        self.assertTrue(line.endswith("1 branch(es), verify skipped, screens skipped, not pushed"), line)

    def test_no_branch_verifies_and_pushes_main(self):
        self.write("a.txt", "changed\n")
        git(self.root, "commit", "-q", "-am", "local")
        line, rc = self.land("--full")
        self.assertEqual(rc, 0, line)
        self.assertEqual(self.calls, ["promote-vm", "vm-disk", "verify", "screens"])
        self.assertRegex(line, r"^LANDED [0-9a-f]+: 0 branch\(es\), verify OK, screens OK 7/7, pushed$")
        self.assertEqual(git(self.root, "rev-parse", "HEAD"), git(self.root, "rev-parse", "origin/main"))

    def test_unpushed_merge_from_a_failed_land_is_refused(self):
        self.branch("old", {"o.txt": "o\n"})
        git(self.root, "merge", "-q", "--no-ff", "-m", "Merge old (its land failed)", "old")
        self.branch("new", {"n.txt": "n\n"})
        line, rc = self.land("new", "--no-verify")
        self.assertEqual(rc, 1)
        self.assertIn("unpushed merge", line)
        line, rc = self.land("new", "--no-verify", "--allow-ahead")
        self.assertEqual(rc, 0, line)

    def test_fast_land_is_the_default(self):
        self.branch("worktree-agent-fast", {"f.txt": "f\n"})
        line, rc = self.land("worktree-agent-fast")
        self.assertEqual(rc, 0, line)
        self.assertEqual(self.calls, ["promote-vm", "clean-worktrees", "vm-target", "check"])  # a VM answers: the check runs there
        self.assertRegex(line, r"^LANDED [0-9a-f]{7,}: 1 branch\(es\), check OK, screens skipped, pushed$")

    def test_fast_land_on_the_pc_when_no_vm_answers(self):
        self.branch("worktree-agent-pc", {"f.txt": "f\n"})
        line, rc = self.land("worktree-agent-pc", "--local")  # only --local uses the PC (test_check_runs_preland_quick_against_origin: no VM fails)
        self.assertEqual(rc, 0, line)
        self.assertEqual(self.calls, ["promote-vm", "clean-worktrees", "check"])  # the PC check: no VM target to cap

    def test_remote_fast_land_caps_the_vm_target_first(self):
        self.branch("worktree-agent-rem", {"f.txt": "f\n"})
        line, rc = self.land("worktree-agent-rem", "--remote")
        self.assertEqual(rc, 0, line)
        self.assertEqual(self.calls, ["promote-vm", "clean-worktrees", "vm-target", "check"])

    def test_docs_only_land_is_merge_and_push(self):
        self.branch("d1", {"docs/a.txt": "a\n", "NOTES.md": "n\n"}, "docs: one")
        self.branch("d2", {"docs/decisions/pending/worktree-agent-d2.md": "## D-pending: Two\n"}, "docs: two")
        line, rc = self.land("d1", "d2")
        self.assertEqual(rc, 0, line)
        self.assertIn("docs only, no check", line)
        self.assertEqual(self.calls, ["promote-vm", "clean-worktrees"])  # no vm-target, no check, no deferred clean
        self.assertEqual(self.regen_calls, 0)
        self.assertEqual(git(self.root, "rev-parse", "HEAD"), git(self.root, "rev-parse", "origin/main"))

    def test_a_code_file_in_the_set_keeps_the_check_and_the_regeneration(self):
        self.branch("d1", {"docs/a.txt": "a\n"}, "docs: one")
        self.branch("c1", {"tools/x.py": "x\n"}, "feat: code")
        line, rc = self.land("d1", "c1", "--no-push")
        self.assertEqual(rc, 0, line)
        self.assertEqual(self.calls, ["promote-vm", "vm-target", "check", "clean-worktrees"])
        self.assertEqual(self.regen_calls, 1)

    def test_dry_run_predicts_the_docs_only_path(self):
        self.branch("d1", {"docs/a.txt": "a\n"}, "docs: one")
        self.branch("c1", {"tools/x.py": "x\n"}, "feat: code")
        line, rc = self.land("d1", "--dry-run")
        self.assertIn("docs only", line)
        self.assertNotIn("check", line.replace("no check", ""))
        line, rc = self.land("d1", "c1", "--dry-run")
        self.assertNotIn("docs only", line)
        self.assertIn("check", line)

    def test_docs_only_never_with_full(self):
        self.branch("d1", {"docs/a.txt": "a\n"}, "docs: one")
        line, rc = self.land("d1", "--full", "--no-push")
        self.assertEqual(rc, 0, line)
        self.assertEqual(self.calls, ["promote-vm", "clean-worktrees", "vm-disk", "verify", "screens"])
        self.assertEqual(self.regen_calls, 1)

    def test_fast_check_failure_stops_before_push(self):
        def bad(c):
            raise land.Fail("check", "PRELAND FAILED: clippy")
        self.branch("worktree-agent-bad", {"g.txt": "g\n"})
        line, rc = self.land("worktree-agent-bad", hooks={**self.hooks, "check": bad})
        self.assertEqual(rc, 1)
        self.assertIn("LAND FAILED at check: PRELAND FAILED: clippy", line)
        self.assertNotEqual(git(self.root, "rev-parse", "HEAD"), git(self.root, "rev-parse", "origin/main"))

    def test_check_runs_preland_quick_against_origin(self):
        seen = []
        c = land.Ctx(land.parse_args([]), self.root, self.reports)
        self.addCleanup(c.close)
        c.run = lambda cmd, **k: (seen.append([str(x) for x in cmd]), (0, "x\nPRELAND OK 3 crates"))[1]
        land.step_check(c)
        self.assertEqual(c.verify_note, "check OK")
        self.assertTrue(seen[-1][2].endswith("preland.py") and seen[-1][3:] == ["--quick", "--vm", "civo", "--full-clippy", "--base", "origin/main", "--keep"], seen)
        c = land.Ctx(land.parse_args([]), self.root, self.reports)  # no VM answers: the land fails, never the PC by itself
        self.addCleanup(c.close)
        with mock.patch.object(land, "vm_available", lambda vm: False):
            self.assertRaises(land.Fail, land.step_check, c)
        c = land.Ctx(land.parse_args(["--local"]), self.root, self.reports)  # --local: PC mode
        self.addCleanup(c.close)
        c.run = lambda cmd, **k: (seen.append([str(x) for x in cmd]), (0, "x\nPRELAND OK 3 crates"))[1]
        land.step_check(c)
        self.assertTrue(seen[-1][2].endswith("preland.py") and seen[-1][3:] == ["--quick", "--local", "--deps", "--base", "origin/main", "--keep"], seen)
        c.run = lambda cmd, **k: (1, "PRELAND FAILED: tests")
        with self.assertRaises(land.Fail):
            land.step_check(c)

    def test_check_with_remote_is_the_old_vm_check(self):
        seen = []
        c = land.Ctx(land.parse_args(["--remote"]), self.root, self.reports)
        self.addCleanup(c.close)
        c.run = lambda cmd, **k: (seen.append([str(x) for x in cmd]), (0, "PRELAND OK 3 crates"))[1]
        land.step_check(c)
        self.assertEqual(seen[-1][3:], ["--quick", "--vm", "civo", "--full-clippy", "--base", "origin/main", "--keep"])

    def stamp(self, tree):
        f = self.reports / "preland-ok" / f"{tree}.txt"
        f.parent.mkdir(parents=True, exist_ok=True)
        f.write_text("tree\n", encoding="utf-8")

    def real_check(self):
        """Hooks that run the real step_check with preland.py stubbed (it records 'preland' in self.calls)."""
        def check(c):
            real = c.run

            def run(cmd, env=None, cwd=None, check=None, timeout=None):
                if cmd[0] == "git":
                    return real(cmd, env, cwd, check)
                self.calls.append("preland")
                return 0, "PRELAND OK"
            c.run = run
            land.step_check(c)
        return {**self.hooks, "check": check}

    def test_stamp_for_the_merged_tree_skips_the_check(self):
        self.branch("worktree-agent-st", {"s.txt": "s\n", "docs/decisions/pending/worktree-agent-st.md": "# stamped one\n"})
        self.stamp(git(self.root, "rev-parse", "worktree-agent-st^{tree}"))  # what preland would write on the branch
        line, rc = self.land("worktree-agent-st", hooks=self.real_check())
        self.assertEqual(rc, 0, line)
        self.assertEqual(self.calls, ["promote-vm", "clean-worktrees", "vm-target"])  # preland never ran
        self.assertRegex(line, r"^LANDED [0-9a-f]{7,}: 1 branch\(es\), check OK \(stamp\), screens skipped, pushed$")

    def test_no_stamp_or_a_moved_main_runs_the_check(self):
        self.branch("worktree-agent-ns", {"n.txt": "n\n"})
        self.stamp("0" * 40)  # a stamp of some other tree
        line, rc = self.land("worktree-agent-ns", hooks=self.real_check())
        self.assertEqual(rc, 0, line)
        self.assertIn("preland", self.calls)
        # main moved after the branch was stamped: the merged tree is a new one, so the stamp of the branch tree does not match
        self.branch("worktree-agent-mv", {"m.txt": "m\n"})
        self.stamp(git(self.root, "rev-parse", "worktree-agent-mv^{tree}"))
        self.write("other.txt", "o\n")
        git(self.root, "add", "-A")
        git(self.root, "commit", "-q", "-m", "main moves on")
        self.calls.clear()
        line, rc = self.land("worktree-agent-mv", "--allow-ahead", hooks=self.real_check())
        self.assertEqual(rc, 0, line)
        self.assertIn("preland", self.calls)

    def test_several_branches_never_use_a_stamp(self):
        self.branch("w1", {"1.txt": "1\n"})
        self.branch("w2", {"2.txt": "2\n"})
        self.stamp(git(self.root, "rev-parse", "w1^{tree}"))
        self.stamp(git(self.root, "rev-parse", "w2^{tree}"))
        line, rc = self.land("w1", "w2", hooks=self.real_check())
        self.assertEqual(rc, 0, line)
        self.assertIn("preland", self.calls)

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
        line, rc = self.land("ok", "bad", "--no-trial")  # the old behaviour: the first conflict fails the land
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
        line, rc = self.land("b", "--full", hooks={**self.hooks, "verify": bad})
        self.assertEqual(rc, 1)
        self.assertRegex(line, r"^LAND FAILED at verify: VERIFY FAILED abc in 3s \(remote gcp\) \(auto-bisect skipped: no last green.*\) \(log .*\)$")
        self.assertNotIn("screens", self.calls)
        self.assertNotEqual(git(self.root, "rev-parse", "HEAD"), git(self.root, "rev-parse", "origin/main"))

    def test_dry_run_changes_nothing(self):
        self.branch("d", {"d.txt": "d\n"})
        head = git(self.root, "rev-parse", "HEAD")
        line, rc = self.land("d", "--dry-run", "--no-push")
        self.assertEqual(rc, 0, line)
        self.assertTrue(line.startswith("LAND DRY-RUN: 1 branch(es); would run: merge d, promote-vm, clean-worktrees, vm-target, check"), line)
        self.assertEqual(git(self.root, "rev-parse", "HEAD"), head)
        self.assertEqual(self.calls, [])

    def test_archive_pending_runs_after_the_merge_and_a_failure_does_not_fail_the_land(self):
        self.branch("worktree-agent-ap", {"a.txt": "a\n"})
        seen = []
        line, rc = self.land("worktree-agent-ap", "--no-push", hooks={**self.hooks, "archive-pending": lambda c: seen.append(list(c.merged))})
        self.assertEqual(rc, 0, line)
        self.assertEqual(seen, [["worktree-agent-ap"]])
        # the real step: an exception inside archive_pending is swallowed (housekeeping), the land goes on
        self.branch("worktree-agent-ap2", {"b.txt": "b\n"})
        with mock.patch.object(land.archive_pending, "run", side_effect=OSError("boom")):
            hooks = {k: v for k, v in self.hooks.items() if k != "archive-pending"}
            line, rc = self.land("worktree-agent-ap2", "--no-push", "--allow-ahead", hooks=hooks)
        self.assertEqual(rc, 0, line)



class OverlayTests(Repo):
    """Golden overlays are promoted in the merge step (PC) and by the promote-vm step (VMs, faked here)."""

    def worktree_with_overlay(self, branch, dirname, files):
        self.branch(branch, {"b.txt": "b\n"})
        wt = Path(self.tmp.name) / dirname
        git(self.root, "worktree", "add", "-q", str(wt), branch)
        ov = wt / "oracle" / "golden-overlay"
        ov.mkdir(parents=True)
        for rel, data in files.items():
            (ov / rel).parent.mkdir(parents=True, exist_ok=True)
            (ov / rel).write_bytes(data)
        return wt, ov

    def test_pc_overlay_is_promoted_with_the_merge(self):
        wt, ov = self.worktree_with_overlay("worktree-agent-abc", "agent-abc", {
            "new.golden": b"fresh\n", "screens/scene1/vanilla.png": b"png", "MANIFEST.sha256": b"cc  new.golden\n"})
        shared = self.root / "oracle" / "golden"  # (untracked, made after the branch: `git add -A` would commit it)
        shared.mkdir(parents=True)
        (shared / "keep.golden").write_bytes(b"keep\n")
        (shared / "new.golden.gz").write_bytes(b"old gz")
        (shared / "MANIFEST.sha256").write_bytes(b"aa  keep.golden\nbb  new.golden.gz\n")
        seen = []
        hooks = {**self.hooks, "promote-vm": lambda c: seen.append(list(c.promote_dirs))}
        line, rc = self.land("worktree-agent-abc", "--no-push", hooks=hooks)
        self.assertEqual(rc, 0, line)
        self.assertIn("golden overlays promoted (2 files)", line)
        self.assertEqual(seen, [["agent-abc"]])
        self.assertEqual((shared / "new.golden").read_bytes(), b"fresh\n")
        self.assertFalse((shared / "new.golden.gz").exists(), "the stale compressed copy goes")
        self.assertEqual((shared / "keep.golden").read_bytes(), b"keep\n")
        self.assertEqual((shared / "screens" / "scene1" / "vanilla.png").read_bytes(), b"png")
        self.assertEqual((shared / "MANIFEST.sha256").read_bytes(), b"aa  keep.golden\ncc  new.golden\n")
        self.assertFalse(ov.exists(), "the overlay is emptied (and removed)")

    def test_branch_without_overlay_keeps_the_final_line(self):
        self.branch("worktree-agent-abd", {"b.txt": "b\n"})
        line, rc = self.land("worktree-agent-abd", "--no-push", "--full")
        self.assertEqual(rc, 0, line)
        self.assertTrue(line.endswith("1 branch(es), verify OK, screens OK 7/7, not pushed"), line)

    def test_pc_promotion_failure_stops_the_land(self):
        wt, ov = self.worktree_with_overlay("worktree-agent-abe", "agent-abe", {"x.golden": b"x"})
        real = land.golden_paths.promote
        land.golden_paths.promote = lambda o, s: ([], 0, {"x.golden": "locked"})
        try:
            line, rc = self.land("worktree-agent-abe", "--no-push")
        finally:
            land.golden_paths.promote = real
        self.assertEqual(rc, 1)
        self.assertRegex(line, r"^LAND FAILED at goldens: agent-abe: could not promote x\.golden \(locked\)")
        self.assertTrue((ov / "x.golden").exists())

    def ctx(self, dirs):
        c = land.Ctx(land.parse_args([]), self.root, self.reports)
        c.promote_dirs = dirs
        self.addCleanup(c.close)
        return c

    def fake_remote(self, answer):
        import remote
        calls = []
        real = remote.promote_overlays
        remote.promote_overlays = lambda vm, snaps: (calls.append((vm, snaps)), answer(vm))[1]
        self.addCleanup(setattr, remote, "promote_overlays", real)
        return calls

    def test_vm_step_counts_and_warns(self):
        two_vms(self)

        def answer(vm):
            if vm == "aws":
                return 0, ["s-agent-abc: PROMOTED 3 1048576: a.golden", "SKIPPED s-agent-abd: a process runs in it"]
            return 255, ["ssh: connect to host failed"]
        calls = self.fake_remote(answer)
        c = self.ctx(["agent-abc", "agent-abd"])
        land.step_promote_vm(c)
        self.assertEqual(calls[0], ("aws", ["s-agent-abc", "s-agent-abd"]))
        self.assertEqual({v for v, _ in calls}, {"oracle", "aws"})
        self.assertEqual(c.promoted, 3)
        self.assertEqual(c.promote_warn, ["aws s-agent-abd busy", "oracle unreachable"])
        self.assertEqual(land.goldens_note(c), "golden overlays promoted (3 files), overlay NOT promoted: aws s-agent-abd busy, oracle unreachable")

    def test_vm_step_failure_stops(self):
        self.fake_remote(lambda vm: (0, ["s-agent-abc: FAILED x.golden: busy", "FAILED s-agent-abc: promotion exit 1"]))
        with self.assertRaises(land.Fail) as e:
            land.step_promote_vm(self.ctx(["agent-abc"]))
        self.assertEqual(e.exception.step, "goldens")
        self.assertIn("remote.py promote agent-abc --vm", e.exception.reason)

    def test_vm_clean_keeps_snapshots_with_an_overlay(self):
        self.assertIn("golden-overlay", land.VM_CLEAN)
        self.assertLess(land.VM_CLEAN.index("golden-overlay"), land.VM_CLEAN.index("git -C"))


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

        def run(cmd, env=None, cwd=None, check=None, timeout=None):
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

    def test_full_gate_always_renders(self):
        import importlib
        c = land.Ctx(land.parse_args(["--full"]), self.root, self.reports)
        self.addCleanup(c.close)
        seen = []
        land.screens_pass = lambda c, label, features: (seen.append(label), 7)[1]
        try:
            land.step_screens(c)
        finally:
            importlib.reload(land)
        self.assertEqual(seen, ["screens (perf-layer)"])  # the shipped feature set only
        c = land.Ctx(land.parse_args(["--full-both"]), self.root, self.reports)
        self.addCleanup(c.close)
        seen.clear()
        land.screens_pass = lambda c, label, features: (seen.append(label), 7)[1]
        try:
            land.step_screens(c)
        finally:
            importlib.reload(land)
        self.assertEqual(seen, ["screens", "screens (perf-layer)"])
        self.assertTrue(c.args.full)  # --full-both implies --full
        self.assertEqual(c.screens_note, "screens OK 7/7")

    def test_screens_not_needed_for_unrelated_diff(self):
        self.touch("docs/x.md")
        c = self.ctx()
        seen = self.fake_run(c, lambda *a: (0, "SCREENS OK 1/1"))
        land.step_screens(c)
        self.assertEqual(seen, [])
        self.assertEqual(c.screens_note, "screens not needed")

    def test_screens_one_pass_with_the_shipped_features(self):
        self.touch("crates/client/src/x.rs")
        c = self.ctx("--full", "--local")
        seen = self.fake_run(c, lambda *a: (0, "noise\nSCREENS OK 140/140"))
        land.step_screens(c)
        self.assertEqual(len(seen), 1)
        self.assertEqual(seen[0][1], {"MC_NO_FOCUS": "1", "MCR_CLIENT_FEATURES": "perf-layer"})
        self.assertEqual(c.screens_note, "screens OK 140/140")

    def test_screens_use_the_cross_build_of_head(self):
        self.touch("crates/client/src/x.rs")
        head = git(self.root, "rev-parse", "HEAD").strip()
        exe_dir = Path(self.root) / "cross-dist"
        self.addCleanup(setattr, land.cross_build, "read_info", land.cross_build.read_info)
        self.addCleanup(setattr, land.cross_build, "out_dir", land.cross_build.out_dir)
        land.cross_build.read_info = lambda profile: {"commit": head, "dirty": False}
        land.cross_build.out_dir = lambda profile: exe_dir
        c = self.ctx("--full-both")
        seen = self.fake_run(c, lambda *a: (0, "noise\nSCREENS OK 140/140"))
        land.step_screens(c)
        self.assertEqual(len(seen), 3)  # the cross build, then the two passes
        exe = str(exe_dir / "mc-client.exe")
        self.assertEqual(seen[1][1], {"MC_NO_FOCUS": "1", "MC_SCREENS_EXE": exe})
        self.assertEqual(seen[2][1], {"MC_NO_FOCUS": "1", "MCR_CLIENT_FEATURES": "perf-layer", "MC_SCREENS_EXE": exe})
        self.assertEqual(c.screens_note, "screens OK 140/140")

    def test_a_failed_cross_build_fails_the_screens_step(self):
        self.touch("crates/client/src/x.rs")
        c = self.ctx("--full")
        seen = self.fake_run(c, lambda *a: (1, "link error"))
        with self.assertRaises(land.Fail) as cm:
            land.step_screens(c)
        self.assertEqual(cm.exception.step, "screens")
        self.assertIn("cross build", cm.exception.reason)
        self.assertEqual(len(seen), 1)  # no screenshot pass without a client

    def test_auto_bisect_scene_rerun_uses_its_own_commit_cross_build(self):
        self.touch("crates/client/src/x.rs")
        old = git(self.root, "rev-parse", "HEAD").strip()
        self.touch("docs/y.md")  # HEAD moves on: the rerun checks out `old`
        exe_dir = Path(self.root) / "cross-screens"
        built = []
        self.addCleanup(setattr, land.cross_build, "read_info", land.cross_build.read_info)
        self.addCleanup(setattr, land.cross_build, "out_dir", land.cross_build.out_dir)
        land.cross_build.read_info = lambda profile: {"commit": built[-1], "dirty": False}
        land.cross_build.out_dir = lambda profile: exe_dir

        def script(cmd, env, n):
            if str(cmd[2]).endswith("cross_build.py"):
                built.append(cmd[cmd.index("--rev") + 1])
                return 0, "CROSS BUILD OK"
            return 0, "SCREENS OK 1/1"
        c = self.ctx("--full")
        seen = self.fake_run(c, script)
        self.assertFalse(land.rerun_failing(c, old, [], ["fog_a"]))
        self.assertEqual(built, [old])  # the bisected commit's own cross build, not HEAD's
        self.assertEqual(seen[-1][1]["MC_SCREENS_EXE"], str(exe_dir / "mc-client.exe"))

    def test_screens_full_both_two_passes_with_env(self):
        self.touch("crates/client/src/x.rs")
        c = self.ctx("--full-both", "--local")
        seen = self.fake_run(c, lambda *a: (0, "noise\nSCREENS OK 140/140"))
        land.step_screens(c)
        self.assertEqual(len(seen), 2)
        self.assertEqual(seen[0][1], {"MC_NO_FOCUS": "1"})
        self.assertEqual(seen[1][1], {"MC_NO_FOCUS": "1", "MCR_CLIENT_FEATURES": "perf-layer"})
        self.assertEqual(c.screens_note, "screens OK 140/140")

    def test_screens_flaky_rerun_passes(self):
        self.touch("tools/screens/scenes/y.txt")
        c = self.ctx("--full-both", "--local")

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

    def test_verify_runs_on_the_pc_without_a_vm_and_release_only(self):
        for argv, remote_ans, local_flag in ((["--full", "--local"], False, True), (["--full", "--local"], True, True),
                                             (["--full"], True, False), (["--full", "--remote"], False, False)):
            c = self.ctx(*argv)
            seen = []
            c.run = lambda cmd, **k: (seen.append([str(x) for x in cmd]), (0, "VERIFY OK abcd1234 in 5s"))[1]
            with mock.patch.object(land, "vm_available", lambda vm, a=remote_ans: a):
                land.step_verify(c)
            on_vm = not local_flag
            self.assertEqual(c.gate_vm, on_vm, argv)
            self.assertTrue(seen[0][2].endswith("remote.py" if on_vm else "verify.py"), seen)
            self.assertEqual(seen[0][-3:], ["--perf-layer", "--export", "--release-only"])
        c = self.ctx("--full-both", "--local")
        seen = []
        c.run = lambda cmd, **k: (seen.append([str(x) for x in cmd]), (0, "VERIFY OK abcd1234 in 5s"))[1]
        land.step_verify(c)
        self.assertEqual(seen[0][-2:], ["--perf-layer", "--export"])  # both profiles, both clippy passes

    def test_mcr_local_keeps_the_gate_on_the_pc(self):
        c = self.ctx("--full")
        with mock.patch.dict(os.environ, {"MCR_LOCAL": "1"}):
            self.assertFalse(land.gate_remote(c))

    def test_local_gate_skips_the_vm_disk_and_target_cleanup(self):
        self.branch("worktree-agent-lg", {"g.txt": "g\n"})
        cleaned = []
        hooks = {**self.hooks, "clean-verify-targets": lambda c: cleaned.append(1)}
        line, rc = self.land("worktree-agent-lg", "--full", "--no-push", "--local", hooks=hooks)
        self.assertEqual(rc, 0, line)
        self.assertEqual(self.calls, ["promote-vm", "clean-worktrees", "verify", "screens"])
        self.assertEqual(cleaned, [])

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


class CleanMergedTests(Repo):
    """clean-merged runs at the start (before the merges) and at the end, also after a failed verify; a VM that cannot be
    cleaned never fails the land (remote.clean_merged_agents is replaced here: no ssh)."""

    def test_start_and_end_around_a_failed_verify(self):
        seen = []
        def bad_verify(c):
            seen.append("verify")
            raise land.Fail("verify", "VERIFY FAILED abcd")
        hooks = {**self.hooks, "clean-merged": lambda c: seen.append(f"clean:{c.clean_phase}"), "verify": bad_verify}
        self.branch("worktree-agent-abc", {"b.txt": "b\n"})
        line, rc = self.land("worktree-agent-abc", "--full", hooks=hooks)
        self.assertEqual(rc, 1)
        self.assertIn("LAND FAILED at verify", line)
        self.assertEqual(seen, ["clean:start", "verify", "clean:end"])

    def test_no_branch_land_cleans_at_start_and_end(self):
        seen = []
        hooks = {**self.hooks, "clean-merged": lambda c: seen.append(c.clean_phase)}
        line, rc = self.land("--no-push", hooks=hooks)
        self.assertEqual(rc, 0, line)
        self.assertEqual(seen, ["start", "end"])

    def test_dry_run_touches_no_vm(self):
        seen = []
        hooks = {**self.hooks, "clean-merged": lambda c: seen.append(c.clean_phase)}
        line, rc = self.land("--dry-run", hooks=hooks)
        self.assertEqual(rc, 0, line)
        self.assertEqual(seen, [])

    def test_unreachable_vm_is_reported_not_fatal(self):
        import remote
        two_vms(self)
        real = remote.clean_merged_agents
        remote.clean_merged_agents = lambda vm, root=None: (255, [f"{vm}: unreachable, merged agents not cleaned"])
        try:
            c = land.Ctx(land.parse_args([]), self.root, self.reports)
            self.addCleanup(c.close)
            c.clean_phase = "start"
            land.step_clean_merged(c)  # no raise
            log = (c.log_path).read_text(encoding="utf-8")
            self.assertIn("aws: unreachable", log)
            self.assertIn("oracle: unreachable", log)
            self.assertNotIn("gcp", log)
            def died(vm, root=None):
                raise SystemExit("[remote] ssh died")
            remote.clean_merged_agents = died
            land.step_clean_merged(c)  # an exit from remote.py is reported too
            self.assertIn("merged agents not cleaned ([remote] ssh died)", c.log_path.read_text(encoding="utf-8"))
        finally:
            remote.clean_merged_agents = real

    def test_generated_conflict_is_regenerated_not_hand_merged(self):
        self.regen_text = "regenerated\n"
        self.branch("g1", {"docs/NOT_PORTED.md": "one\n", "g1.txt": "1\n"}, "feat: one")  # code too: a docs-only set skips the regeneration
        self.branch("g2", {"docs/NOT_PORTED.md": "two\n", "g2.txt": "2\n"}, "feat: two")
        line, rc = self.land("g1", "g2", "--no-push")
        self.assertEqual(rc, 0, line)
        subjects = git(self.root, "log", "--format=%s", "-3").splitlines()
        # g2 conflicts with g1's merge only in NOT_PORTED: its merge commit holds the regenerated text, and the
        # post-merge regeneration finds nothing to change
        self.assertEqual(subjects[:2], ["Merge g2: feat: two", "Merge g1: feat: one"])
        self.assertEqual((self.root / "docs/NOT_PORTED.md").read_text(encoding="utf-8"), "regenerated\n")
        self.assertEqual(self.regen_calls, 2)  # once for the conflict, once after all merges
        self.assertFalse((self.root / ".git" / "MERGE_HEAD").exists())
        self.assertEqual(git(self.root, "status", "--porcelain", "--untracked-files=no"), "")

    def test_conflict_in_generated_and_other_files_still_aborts(self):
        self.branch("m1", {"docs/NOT_PORTED.md": "one\n", "a.txt": "one\n"})
        self.branch("m2", {"docs/NOT_PORTED.md": "two\n", "a.txt": "two\n"})
        line, rc = self.land("m1", "m2", "--no-push", "--no-trial")
        self.assertEqual(rc, 1)
        self.assertIn("LAND FAILED at merge: conflict merging m2 in: a.txt, docs/NOT_PORTED.md (merge aborted)", line)
        self.assertEqual(self.regen_calls, 0)
        self.assertFalse((self.root / ".git" / "MERGE_HEAD").exists())

    def test_post_merge_regeneration_commits_a_change(self):
        self.regen_text = "fresh\n"
        line, rc = self.land("--no-push")
        self.assertEqual(rc, 0, line)
        self.assertEqual(git(self.root, "log", "--format=%s", "-2").splitlines(), ["docs: regenerate NOT_PORTED", "base"])
        self.assertIn(land.TRAILER, git(self.root, "log", "-1", "--format=%B"))
        self.assertEqual(self.regen_calls, 1)

    def test_post_merge_regeneration_without_change_makes_no_commit(self):
        line, rc = self.land("--no-push")
        self.assertEqual(rc, 0, line)
        self.assertEqual(git(self.root, "log", "--format=%s", "-1"), "base")

    def test_promote_vm_covers_agent_branches_merged_by_hand(self):
        import remote
        self.branch("worktree-agent-zed", {"z.txt": "z\n"}, "feat: z")
        git(self.root, "merge", "-q", "--no-ff", "-m", "Merge worktree-agent-zed by hand", "worktree-agent-zed")
        self.branch("worktree-agent-open", {"o.txt": "o\n"}, "feat: open")  # not merged: not promoted
        seen = []
        real = (remote.promote_overlays, remote.AUTO_VMS)
        remote.promote_overlays = lambda vm, snaps: (seen.append((vm, snaps)), (0, []))[1]
        remote.AUTO_VMS = ("aws",)
        hooks = {k: v for k, v in self.hooks.items() if k != "promote-vm"}
        try:
            line, rc = self.land("--no-push", hooks=hooks)
        finally:
            remote.promote_overlays, remote.AUTO_VMS = real
        self.assertEqual(rc, 0, line)
        self.assertEqual(seen, [("aws", ["s-agent-zed"])])


def two_vms(case):
    """The VM steps walk every VM of remote.AUTO_VMS; these tests name two (the Oracle-only production list holds one)."""
    import remote
    p = mock.patch.object(remote, "AUTO_VMS", ("aws", "oracle"))
    p.start()
    case.addCleanup(p.stop)


class BranchDirsTests(Repo):
    """clean-branch-dirs runs after the push, on the land's VM and the other VMs that answer, with the merged branches; a
    failure is reported and never fails the land (remote.clean_branch_dirs is replaced here: no ssh)."""

    def real_clean_hooks(self):
        return {k: v for k, v in self.hooks.items() if k != "clean-branch-dirs"}

    def test_runs_after_the_push_and_not_on_no_push(self):
        import remote
        seen = []
        real = remote.clean_branch_dirs
        remote.clean_branch_dirs = lambda vm, branches: (seen.append((vm, list(branches))), (0, []))[1]
        hooks = {**self.real_clean_hooks(), "push": lambda c: seen.append("push")}
        try:
            self.branch("worktree-agent-abc", {"b.txt": "b\n"})
            line, rc = self.land("worktree-agent-abc", hooks=hooks)
            self.assertEqual(rc, 0, line)
            self.assertEqual(seen, ["push"] + [(vm, ["worktree-agent-abc"]) for vm in remote.AUTO_VMS])
            seen.clear()
            line, rc = self.land("--no-push", hooks=hooks)
            self.assertEqual(seen, [])  # no push, nothing merged here: no VM work
        finally:
            remote.clean_branch_dirs = real

    def test_a_failing_vm_is_reported_not_fatal(self):
        import remote
        def died(vm, branches):
            raise SystemExit("[remote] ssh failed")
        real = remote.clean_branch_dirs
        remote.clean_branch_dirs = died
        try:
            self.branch("worktree-agent-abc", {"b.txt": "b\n"})
            line, rc = self.land("worktree-agent-abc", hooks=self.real_clean_hooks())
            self.assertEqual(rc, 0, line)
            self.assertTrue(line.startswith("LANDED"), line)
        finally:
            remote.clean_branch_dirs = real


class HelperTests(unittest.TestCase):
    def test_conflict_is_generated(self):
        self.assertTrue(land.conflict_is_generated(["docs/NOT_PORTED.md"]))
        self.assertTrue(land.conflict_is_generated(["docs/NOT_PORTED.md", "docs/reports/np-triage.md"]))
        self.assertFalse(land.conflict_is_generated([]))
        self.assertFalse(land.conflict_is_generated(["docs/NOT_PORTED.md", "a.txt"]))
        self.assertFalse(land.conflict_is_generated(["docs/NOT_PORTED.md.orig"]))

    def test_merged_agent_snaps(self):
        self.assertEqual(land.merged_agent_snaps(["main", "worktree-agent-ab12", "feat-x", "worktree-agent-",
                                                  "worktree-agent-ab12"]), ["s-agent-ab12"])
        self.assertEqual(land.merged_agent_snaps(["worktree-agent-afd6f8f6c50e1567e"]), ["s-agent-afd6f8f6c50e1567e"])
        self.assertEqual(land.merged_agent_snaps([]), [])

    def test_main_exports_land_heavy_class(self):
        import inspect
        self.assertIn('os.environ["MCR_HEAVY_CLASS"] = "0"', inspect.getsource(land.main))  # remote.job_env forwards it to the VM job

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


class VmTargetTests(Repo):
    """The VM cleanups: vm-target before the fast check, the verify targets after the --full gate. remote.ssh is replaced."""

    def ctx(self):
        c = land.Ctx(land.parse_args([]), self.root, self.reports)
        self.addCleanup(c.close)
        return c

    def fake_ssh(self, *replies):
        """A remote.ssh stand-in: returns (rc, out) from `replies` in turn; sent = [(vm, script text)] of each call."""
        sent, it = [], iter(replies)

        def ssh(vm, cmd, stdin=None, check=True, retries=3):
            sent.append((vm, stdin.decode() if stdin else ""))
            rc, out = next(it)
            return rc, out.encode(), b""
        ssh.sent = sent
        return ssh

    def log(self, c):
        c._log.flush()
        return c.log_path.read_text(encoding="utf-8")

    def test_parse_size_gb(self):
        self.assertEqual(land.parse_size_gb("junk\nSIZE 1048576\n"), 1.0)
        self.assertEqual(land.parse_size_gb("SIZE 0\n"), 0.0)
        self.assertIsNone(land.parse_size_gb(""))

    def test_over_cap_target_is_deleted_before_the_check(self):
        import remote
        size_kib = (land.TARGET_CAP_GB + 64) * (1 << 20)
        fake = self.fake_ssh((0, f"SIZE {size_kib}\n"), (0, "removed target-s-main\n"))
        c = self.ctx()
        with mock.patch.object(remote, "ssh", fake):
            land.step_vm_target(c)
        self.assertEqual([vm for vm, _ in fake.sent], ["civo", "civo"])
        self.assertIn("NAME=target-s-main", fake.sent[0][1])  # the main checkout's target (snapname_for: s-<dir name>)
        self.assertIn("NAMES=target-s-main", fake.sent[1][1])
        self.assertIn("in_use()", fake.sent[1][1])  # a running process's target is kept
        self.assertIn("removed target-s-main", self.log(c))

    def test_target_under_the_cap_is_kept(self):
        import remote
        fake = self.fake_ssh((0, f"SIZE {10 * (1 << 20)}\n"))
        c = self.ctx()
        with mock.patch.object(remote, "ssh", fake):
            land.step_vm_target(c)
        self.assertEqual(len(fake.sent), 1)
        self.assertIn("target-s-main is 10.0 GB (cap 50 GB)", self.log(c))

    def test_unreachable_vm_or_failed_delete_only_reports(self):
        import remote
        c = self.ctx()
        with mock.patch.object(remote, "ssh", self.fake_ssh((255, ""))):
            land.step_vm_target(c)  # no exception: the check goes on
        self.assertIn("not checked (unreachable)", self.log(c))
        c = self.ctx()
        with mock.patch.object(remote, "ssh", self.fake_ssh((0, f"SIZE {99 * (1 << 20)}\n"), (1, ""))):
            land.step_vm_target(c)
        self.assertIn("ssh exit 1", self.log(c))
        c = self.ctx()

        def boom(*a, **k):
            raise SystemExit("[remote] ssh aws failed")
        with mock.patch.object(remote, "ssh", boom):
            land.step_vm_target(c)
        self.assertIn("not cleaned ([remote] ssh aws failed)", self.log(c))

    def test_verify_targets_are_removed_by_name(self):
        import remote
        fake = self.fake_ssh((0, "removed target-verify\nremoved target-verify-perf\n"))
        c = self.ctx()
        with mock.patch.object(remote, "ssh", fake):
            land.step_clean_verify_targets(c)
        self.assertIn("NAMES='target-verify target-verify-perf'", fake.sent[0][1])
        self.assertIn("removed target-verify-perf", self.log(c))

    def test_verify_targets_cleaned_after_the_full_gate_success_or_failure(self):
        cleaned = []

        def rec(c):
            cleaned.append(list(self.calls))
        def bad_verify(c):
            raise land.Fail("verify", "VERIFY FAILED abc")
        hooks = {**self.hooks, "clean-verify-targets": rec}
        line, rc = self.land("--full", "--no-push", hooks=hooks)
        self.assertEqual(rc, 0, line)
        self.assertEqual(cleaned, [["promote-vm", "vm-disk", "verify", "screens"]])  # after the gate
        line, rc = self.land("--full", "--no-push", hooks={**hooks, "verify": bad_verify})
        self.assertEqual(rc, 1, line)
        self.assertEqual(len(cleaned), 2)

    def test_no_verify_cleanup_without_the_gate(self):
        cleaned = []
        hooks = {**self.hooks, "clean-verify-targets": lambda c: cleaned.append(1)}
        self.branch("worktree-agent-fastone", {"f.txt": "f\n"})
        line, rc = self.land("worktree-agent-fastone", hooks=hooks)
        self.assertEqual(rc, 0, line)
        line, rc = self.land("--full", "--no-verify", "--no-push", hooks=hooks)
        self.assertEqual(rc, 0, line)
        self.assertEqual(cleaned, [])


if __name__ == "__main__":
    unittest.main()
