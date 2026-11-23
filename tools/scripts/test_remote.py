#!/usr/bin/env python3
"""Unit tests for the disk guard (D1): the pure parts of remote.py (estimate table, df parsing, dir selection, refusal
message, remote listing parse) and oracle.py's drop of a matching rerun golden. Nothing here touches a VM.

Run: python -I tools/scripts/test_remote.py
"""
import doctest
import io
import json
import os
import sys
import tempfile
import time
import subprocess
import unittest
from unittest import mock
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
os.environ["MCR_LEASE_DIR"] = tempfile.mkdtemp(prefix="mcr-leases-")  # the tests never read or write the PC's real leases
import oracle  # noqa: E402
import remote  # noqa: E402
GB = remote.GB

DF = "Filesystem 1-blocks Used Available Use% Mounted on\n/dev/sda1 250000000000 240000000000 10000000000 97% /\n"


class Estimates(unittest.TestCase):
    def test_table(self):
        self.assertEqual(remote.disk_estimate_gb("mutate", 8), 120)
        self.assertEqual(remote.disk_estimate_gb("mutate", 1), 15)
        self.assertEqual(remote.disk_estimate_gb("verify"), 20)
        self.assertEqual(remote.disk_estimate_gb("test"), 10)

    def test_capture(self):
        self.assertEqual(remote.disk_estimate_gb("capture", suites=["a"]), 1)
        self.assertEqual(remote.disk_estimate_gb("capture", suites=["s"] * 39), 39)
        self.assertEqual(remote.disk_estimate_gb("capture", suites=["s"] * 40), 50)
        self.assertEqual(remote.disk_estimate_gb("capture", suites=["all"]), 50)


class Df(unittest.TestCase):
    def test_parse(self):
        self.assertEqual(remote.parse_df(DF), (250000000000, 240000000000, 10000000000))

    def test_wrapped_name(self):
        wrapped = "Filesystem 1-blocks Used Available Use% Mounted on\n/dev/mapper/a-very-long-name\n 100 60 40 60% /home\n"
        self.assertEqual(remote.parse_df(wrapped), (100, 60, 40))


def entry(name, idle, gib, in_use=False):
    return {"name": name, "idle": idle, "bytes": gib * remote.GB, "in_use": in_use}


class Deletable(unittest.TestCase):
    def test_rules(self):
        got = remote.pick_deletable([
            entry("target0", 31, 12), entry("target1", 30, 18),  # exactly 30 min is not idle for more than 30
            entry("target2", 90, 15, True),  # a process uses it
            entry("target-s-agent-ab", 31, 26), entry("target-s-agent-cd", 29, 26),  # agent dirs: idle over 30 min
            entry("s-agent-ab", 500, 1), entry("target-verify", 9999, 36), entry("target-s-mc", 9999, 26)])
        self.assertEqual([d["name"] for d in got], ["target-s-agent-ab", "target0", "s-agent-ab"])
        self.assertEqual(remote.GC_MIN_IDLE_MIN, 30)

    def test_listing_roundtrip(self):
        free, entries = remote.parse_listing("DF /dev/sda1 250 240 10 97% /\nDIR target1 45 1048576 0\nDIR target2 99 1024 1\nnoise\n")
        self.assertEqual(free, 10)
        self.assertEqual(entries, [{"name": "target1", "idle": 45, "bytes": 1 << 30, "in_use": False},
                                   {"name": "target2", "idle": 99, "bytes": 1 << 20, "in_use": True}])
        self.assertEqual([d["name"] for d in remote.pick_deletable(entries)], ["target1"])


class Refusal(unittest.TestCase):
    def test_message(self):
        msg = remote.format_refusal("gcp", "mutate -n 8", 120, 10 * remote.GB, [entry("target1", 40, 18), entry("target0", 40, 12)])
        self.assertIn("only 10.0 GB free", msg)
        self.assertIn("mutate -n 8 needs about 120 GB", msg)
        self.assertIn("--force-disk", msg)
        self.assertLess(msg.index("target1"), msg.index("target0"))
        self.assertIn("30.0 GB in all", msg)

    def test_nothing_to_delete(self):
        self.assertIn("no idle target", remote.format_refusal("gcp", "test", 10, 0, []))


class Overlays(unittest.TestCase):
    """The golden overlay parts of the guard / status (docs/ref/ORACLE.md)."""

    def test_capture_estimate_adds_the_overlay_copy(self):
        self.assertEqual(remote.disk_estimate_gb("capture", suites=["a", "b"], shadow_bytes=0), 2)
        self.assertEqual(remote.disk_estimate_gb("capture", suites=["a", "b"], shadow_bytes=5 * remote.GB + 1), 8)
        self.assertEqual(remote.disk_estimate_gb("capture", suites=["all"], shadow_bytes=99 * remote.GB), 50)
        self.assertEqual(remote.disk_estimate_gb("verify", shadow_bytes=remote.GB), 20)

    def test_parse_shadow(self):
        self.assertEqual(remote.parse_shadow("1000 golden\n100 gz\n"), 1000 + 100 * remote.GZ_RATIO)
        self.assertEqual(remote.parse_shadow(""), 0)

    def test_parse_and_format(self):
        text = "DF /dev/sda1 250 240 10 97% /\nOVERLAY s-agent-a 1048576 3\nOVERLAY s-agent-b 2097152 5\nDIR target1 45 1024 0\n"
        ov = remote.parse_overlays(text)
        self.assertEqual([o["snap"] for o in ov], ["s-agent-b", "s-agent-a"])
        lines = remote.format_overlays(ov)
        self.assertIn("3.0 GB in all in 2 snapshot(s)", lines[0])
        self.assertIn("s-agent-b/oracle/golden-overlay  (5 files)", lines[1])
        self.assertIn("none", remote.format_overlays([])[0])
        free, entries = remote.parse_listing(text)  # the listing parser ignores the OVERLAY lines
        self.assertEqual((free, [e["name"] for e in entries]), (10, ["target1"]))

    def test_refusal_lists_overlays_and_protects_their_snapshots(self):
        entries = [entry("s-agent-a", 500, 3), entry("s-agent-b", 500, 2)]
        protected = {"s-agent-a"}
        got = remote.pick_deletable(entries, protected)
        self.assertEqual([d["name"] for d in got], ["s-agent-b"])
        msg = remote.format_refusal("gcp", "capture", 5, 0, got, [{"snap": "s-agent-a", "bytes": 3 * remote.GB, "files": 2}])
        self.assertIn("golden overlays: 3.0 GB", msg)
        self.assertIn("s-agent-a/oracle/golden-overlay", msg)

    def test_snapshot_names(self):
        self.assertEqual(remote.snapname_for("agent-ab12"), "s-agent-ab12")
        self.assertEqual(remote.snapname_for("a b"), "s-a_b")
        self.assertEqual(remote.snapname_for("x" * 60), "s-" + "x" * 40)

    def test_scripts_format_and_protect_overlays(self):
        remote.CLEAN % 3  # no stray % in the script text
        self.assertIn("golden-overlay", remote.CLEAN)
        self.assertIn("OVERLAY", remote.LIST_DIRS)
        self.assertIn("-e oracle/golden-overlay", remote.SNAP_PREP)
        self.assertIn("OVERLAY_SRC", remote.SNAP_PREP)

    def test_overlay_loop_runs_under_bash(self):
        import os
        import subprocess
        bash = next((b for b in ("C:/Program Files/Git/bin/bash.exe", "/usr/bin/bash") if os.path.exists(b)), None)
        if not bash:
            self.skipTest("no bash")
        with tempfile.TemporaryDirectory() as td:
            home = Path(td)
            ov = home / "mcwt" / "s-agent-a" / "oracle" / "golden-overlay"
            ov.mkdir(parents=True)
            (ov / "x.golden").write_bytes(b"x" * 5000)
            (ov / "y.golden").write_bytes(b"y")
            (home / "mcwt" / "s-agent-b" / "oracle").mkdir(parents=True)  # no overlay
            p = subprocess.run([bash, "-s"], input=remote.OVERLAYS_SH.encode(), capture_output=True,
                               env={**os.environ, "HOME": home.as_posix()}, timeout=60)
            got = remote.parse_overlays(p.stdout.decode())
            self.assertEqual([(o["snap"], o["files"]) for o in got], [("s-agent-a", 2)], p.stderr.decode())
            self.assertGreaterEqual(got[0]["bytes"], 4096)


class MutateOverlay(unittest.TestCase):
    """VM layout (~/mcwt/s-<name> the snapshot, ~/mcwt/w<N> the mutation worktrees): a mutant's worktree reads the snapshot's
    golden overlay first (worktree.link_overlay), so a test that reads an unlanded golden does not fail the baseline."""

    def setUp(self):
        import worktree
        self.worktree = worktree
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.home = Path(self.tmp.name) / "home"
        self.snap = self.home / remote.REMOTE_WT / remote.snapname_for("agent-a7c795f894e39af5c")
        self.ov = self.snap / "oracle" / "golden-overlay"
        self.ov.mkdir(parents=True)
        (self.ov / "worldsounds.golden").write_bytes(b"captured")
        self.w0 = self.home / remote.REMOTE_WT / "w0"
        (self.w0 / "oracle" / "golden").mkdir(parents=True)  # the shared dir (a link on the VM; a dir here is enough)

    def test_snapshot_overlay_is_the_snapshots_own(self):
        self.assertEqual(self.snap.name, "s-agent-a7c795f894e39af5c")
        self.assertEqual(self.ov.relative_to(self.home).as_posix(), "mcwt/s-agent-a7c795f894e39af5c/oracle/golden-overlay")

    def test_link_makes_the_overlay_read_first(self):
        import golden_paths as gp
        self.worktree.link_overlay(self.w0, self.ov)
        self.assertTrue(gp.is_link(self.w0 / "oracle" / "golden-overlay"))
        dirs = gp.read_dirs(self.w0, env={"MCR_GOLDEN_OVERLAY": "1"})
        self.assertEqual(dirs[0].resolve(), self.ov.resolve())
        self.assertEqual(gp.find("worldsounds.golden", self.w0, env={"MCR_GOLDEN_OVERLAY": "1"}).read_bytes(), b"captured")
        # a relink to the same overlay is a no-op; a link to another snapshot replaces it; None removes it
        self.worktree.link_overlay(self.w0, self.ov)
        other = self.home / remote.REMOTE_WT / "s-agent-other" / "oracle" / "golden-overlay"
        other.mkdir(parents=True)
        self.worktree.link_overlay(self.w0, other)
        self.assertEqual((self.w0 / "oracle" / "golden-overlay").resolve(), other.resolve())
        self.worktree.link_overlay(self.w0, None)
        self.assertFalse((self.w0 / "oracle" / "golden-overlay").exists())
        self.assertTrue(other.is_dir())  # removing the link never touches the snapshot's files

    def test_missing_overlay_and_real_captures_are_handled(self):
        self.worktree.link_overlay(self.w0, self.home / "no-such-overlay")  # nothing to link
        self.assertFalse((self.w0 / "oracle" / "golden-overlay").exists())
        real = self.w0 / "oracle" / "golden-overlay"
        real.mkdir()
        (real / "keep.golden").write_text("mine")
        with self.assertRaises(SystemExit):
            self.worktree.link_overlay(self.w0, self.ov)
        self.assertEqual((real / "keep.golden").read_text(), "mine")


class RerunDrop(unittest.TestCase):
    def test_match_deletes_mismatch_keeps(self):
        with tempfile.TemporaryDirectory() as td:
            old = oracle.BUILD
            oracle.BUILD = Path(td)
            oracle.WORLDS.update({"worldsame": {}, "worlddiff": {}})
            try:
                rerun = Path(td) / "rerun"
                rerun.mkdir()
                for suite in ("worldsame", "worlddiff"):
                    (rerun / oracle.golden_name(suite)).write_bytes(b"x")
                oracle.drop_matching_rerun("worldsame", "aa", "aa")
                oracle.drop_matching_rerun("worlddiff", "aa", "bb")
                self.assertFalse((rerun / oracle.golden_name("worldsame")).exists())
                self.assertTrue((rerun / oracle.golden_name("worlddiff")).exists())
                oracle.drop_matching_rerun("worldsame", "aa", "aa")  # already gone: no error
            finally:
                oracle.BUILD = old
                oracle.WORLDS.pop("worldsame", None)
                oracle.WORLDS.pop("worlddiff", None)


class MergedAgents(unittest.TestCase):
    """clean-merged (land.py start and end): which ~/mcwt dirs go, and which stay, from the lists of the VM and the PC."""

    def plan(self, names, merged, present, in_use=(), overlay=(), live=()):
        return {n: (a, why) for n, a, why in
                remote.clean_merged_plan(names, set(merged), set(present), set(in_use), set(overlay), set(live))}

    def test_merged_but_worktree_present_is_kept(self):
        # a running agent whose branch tip is a main commit: merged, yet its local worktree still exists
        p = self.plan(["s-agent-r", "target-s-agent-r"], merged={"r"}, present={"r"}, live={"r"})
        self.assertEqual(p["s-agent-r"], ("keep", "agent r has a local worktree"))
        self.assertEqual(p["target-s-agent-r"][0], "keep")
        # the same id once its worktree is gone (clean-worktrees after the merge) is removed
        p = self.plan(["s-agent-r"], merged={"r"}, present={"r"}, live=set())
        self.assertEqual(p["s-agent-r"][0], "remove")
        # a gone branch with a worktree still present is kept too
        p = self.plan(["s-agent-g"], merged=set(), present=set(), live={"g"})
        self.assertEqual(p["s-agent-g"][0], "keep")

    def test_agent_dir_ids(self):
        self.assertEqual(remote.agent_dir_id("s-agent-afd6f8f6c50e1567e"), "afd6f8f6c50e1567e")
        self.assertEqual(remote.agent_dir_id("target-s-agent-ab12"), "ab12")
        self.assertEqual(remote.agent_dir_id("target-s-agent-ab12-clippy-perf"), "ab12")
        for other in ("target-verify", "target-clippy", "target-verify-perf", "target-clippy-perf", "target8", "w12", "s-agent-"):
            self.assertIsNone(remote.agent_dir_id(other), other)

    def test_merged_and_gone_are_removed(self):
        p = self.plan(["s-agent-a", "target-s-agent-a", "s-agent-g", "target-s-agent-g"], merged={"a"}, present={"a"})
        self.assertEqual({n: a for n, (a, _) in p.items()},
                         {"s-agent-a": "remove", "target-s-agent-a": "remove", "s-agent-g": "remove", "target-s-agent-g": "remove"})
        self.assertIn("merged into main", p["s-agent-a"][1])
        self.assertIn("no longer exists", p["s-agent-g"][1])

    def test_unmerged_branch_is_kept_even_when_idle(self):
        p = self.plan(["s-agent-u", "target-s-agent-u"], merged=set(), present={"u"})
        self.assertEqual({a for a, _ in p.values()}, {"keep"})
        self.assertIn("not merged", p["s-agent-u"][1])

    def test_merged_but_in_use_is_kept(self):
        p = self.plan(["s-agent-a", "target-s-agent-a"], merged={"a"}, present={"a"}, in_use={"target-s-agent-a"})
        self.assertEqual(p["s-agent-a"][0], "remove")
        self.assertEqual(p["target-s-agent-a"], ("keep", "a process uses it"))

    def test_gone_but_overlay_holds_files_is_kept(self):
        p = self.plan(["s-agent-g"], merged=set(), present=set(), overlay={"s-agent-g"})
        self.assertEqual(p["s-agent-g"], ("keep", "unpromoted golden overlay"))

    def test_unmerged_wins_over_everything_and_other_dirs_are_never_listed(self):
        names = ["target-verify", "target-clippy", "target-verify-perf", "target-clippy-perf", "s-agent-x", "target8"]
        p = self.plan(names, merged=set(), present={"x"}, in_use={"s-agent-x"})
        self.assertEqual(p, {"s-agent-x": ("keep", "branch worktree-agent-x is not merged into main")})
        self.assertEqual(remote.clean_merged_plan(["target-verify"], set(), set()), [])

    def test_order_follows_the_listing(self):
        out = remote.clean_merged_plan(["target-s-agent-b", "s-agent-b", "s-agent-a"], {"a", "b"}, {"a", "b"})
        self.assertEqual([n for n, _, _ in out], ["target-s-agent-b", "s-agent-b", "s-agent-a"])


class JobEnv(unittest.TestCase):
    def test_no_sccache_flag_sets_the_env_switch(self):
        import argparse
        self.enterContext(mock.patch.dict(os.environ, {"MCR_HEAVY_CLASS": ""}))  # a land runs these tests with MCR_HEAVY_CLASS=0
        self.assertEqual(remote.job_env(argparse.Namespace(no_sccache=True)), {"MCR_NO_SCCACHE": "1"})
        self.assertEqual(remote.job_env(argparse.Namespace(no_sccache=False)), {})
        self.assertEqual(remote.job_env(argparse.Namespace()), {})

    def test_clippy_runs_verifys_passes_in_its_own_snapshot(self):
        import inspect
        src = inspect.getsource(remote.cmd_clippy)
        self.assertIn("clippy_passes(", src)
        self.assertIn('name + "-lint"', src)
        self.assertIn("verify.CLIPPY_PASSES", inspect.getsource(remote.clippy_passes))
        self.assertEqual([a for _, a, _ in remote.clippy_passes()], [a for _, a, _ in remote.verify.CLIPPY_PASSES])

    def test_one_pass_is_the_perf_feature_set_over_the_touched_crates(self):
        (label, args, suffix), = remote.clippy_passes(["client", "mc-core"], True)
        self.assertEqual(suffix, "clippy-perf")
        self.assertEqual(args[:5], ("-p", "client", "-p", "mc-core", "--all-targets"))
        feats = [args[i + 1] for i, x in enumerate(args) if x == "--features"]
        self.assertEqual(feats, [f for f in remote.verify.PERF_FEATURES if f.split("/")[0] in ("client", "mc-core")])
        (_, args, _), = remote.clippy_passes([], True)  # no crate named: the workspace, every perf feature
        self.assertEqual(args[:2], ("--workspace", "--all-targets"))
        self.assertEqual([args[i + 1] for i, x in enumerate(args) if x == "--features"], list(remote.verify.PERF_FEATURES))

    def test_clippy_job_is_locked_and_capped_to_eight_jobs(self):
        body = remote.clippy_body("s-agent-x", remote.clippy_passes(["mc-core"], True))
        self.assertIn("flock -w 7200 -E 99 /tmp/mcwt-locks/heavy-clippy.lock bash -c", body)
        self.assertIn("CARGO_BUILD_JOBS=8", body)
        self.assertIn("target-s-agent-x-clippy-perf", body)
        self.assertEqual(body.count("clippy -p mc-core"), 1)
        two = remote.clippy_body("s-agent-x", remote.clippy_passes())
        self.assertIn('target-s-agent-x-clippy"', two)  # the two workspace passes: unchanged dirs
        self.assertIn("target-s-agent-x-clippy-perf", two)

    def test_package_needs_one_pass(self):
        import argparse
        with self.assertRaises(SystemExit):
            remote.cmd_clippy(argparse.Namespace(package=["mc-core"], one_pass=False))

    def test_test_job_creates_the_reports_dir_before_testpar_writes_its_report(self):
        import inspect
        self.assertEqual(remote.REPORTS_DIR_SH, 'mkdir -p "$HOME/mcwt/reports"; ')
        src = inspect.getsource(remote.cmd_test)
        self.assertLess(src.index("{REPORTS_DIR_SH}"), src.index("testpar.py"))

    def test_test_job_caps_cargo_jobs_and_the_probe_counts_sccache(self):
        import inspect
        self.assertIn("CARGO_BUILD_JOBS=$(( J < {cj} ? J : {cj} )) MCR_HEAVY_SLOTS={vm_slots(vm)}", inspect.getsource(remote.cmd_test))
        self.assertIn("/tmp/mcwt-sccache", remote.PROBE_SH)
        self.assertEqual(remote.parse_dirs("DIR 5 /tmp/mcwt-sccache\nDIR 2 target-s-x"), {"/tmp/mcwt-sccache": 5120, "target-s-x": 2048})


class HeavyClass(unittest.TestCase):
    def test_job_env_forwards_the_heavy_class_only_when_set(self):
        import argparse
        ns = argparse.Namespace(no_sccache=False)
        with mock.patch.dict(os.environ, {"MCR_HEAVY_CLASS": "0"}):
            self.assertEqual(remote.job_env(ns), {"MCR_HEAVY_CLASS": "0"})
        with mock.patch.dict(os.environ, {"MCR_HEAVY_CLASS": "x"}):
            self.assertEqual(remote.job_env(ns), {})
        env = {k: v for k, v in os.environ.items() if k != "MCR_HEAVY_CLASS"}
        with mock.patch.dict(os.environ, env, clear=True):
            self.assertEqual(remote.job_env(argparse.Namespace(no_sccache=True)), {"MCR_NO_SCCACHE": "1"})


class JobIds(unittest.TestCase):
    """Two jobs started in the same second must not share a job dir (the second would overwrite the first's job.sh while
    bash reads it). No VM touched: ssh is mocked."""
    BODY = 'python3 -I tools/scripts/testpar.py --root "$PWD" -p server-manager --no-doc'

    def _start_twice(self):
        with mock.patch("time.strftime", return_value="1028-235118"), \
                mock.patch.object(remote, "ssh", return_value=(0, b"", b"")) as ssh:
            ids = [remote.start_job("gcp", "test", "s-x", "f" * 40, self.BODY) for _ in range(2)]
        return ids, ssh

    def test_same_second_gives_distinct_ids(self):
        (a, b), _ = self._start_twice()
        self.assertNotEqual(a, b)
        for job in (a, b):
            self.assertRegex(job, r"^test-1028-235118-[0-9a-f]{6}$")

    def test_wrapper_makes_its_own_job_dir_without_mkdir_p(self):
        # a plain mkdir of the job dir fails on an id in use (the start then fails) instead of replacing its script
        (a, b), ssh = self._start_twice()
        for job, call in zip((a, b), ssh.call_args_list):
            wrapper = call.args[1]
            self.assertTrue(wrapper.startswith(f"mkdir -p $HOME/mcwt/jobs && mkdir $HOME/mcwt/jobs/{job} && "
                                               f"cat > $HOME/mcwt/jobs/{job}/job.sh"), wrapper)
            # every step chained with && so a failed mkdir makes the ssh call fail (a `;` would report success)
            self.assertTrue(wrapper.endswith("&) && echo started"), wrapper)

    def test_job_script_exports_and_touches_its_lease_and_every_poll_renews_it(self):
        (a, _), ssh = self._start_twice()
        script = ssh.call_args_list[0].kwargs["stdin"].decode()
        self.assertIn(f'export MCR_JOB_LEASE="$HOME/mcwt/jobs/{a}/lease"; touch "$MCR_JOB_LEASE"', script)
        self.assertIn('touch "$d/lease"', remote.poll_cmd(a))

    def test_full_and_land_test_jobs_get_j_from_nproc_per_slot_but_k_jobs_do_not(self):
        import argparse
        seen = []

        def fake_run(vm, kind, name, sha, body, env=None):
            seen.append(body)
            return "job", 0

        def go(args, env):
            ns = argparse.Namespace(args=args, vm="gcp", no_goldens=True, force_disk=False, dry_run=False)
            with mock.patch.object(remote, "resolve_vm", return_value="gcp"), mock.patch.object(remote, "snapshot_commit", return_value="a" * 40), \
                    mock.patch.object(remote, "sync"), mock.patch.object(remote, "run", fake_run), mock.patch.object(remote, "scp_from"), \
                    mock.patch.object(remote, "job_env", return_value={}), mock.patch.dict(os.environ, env):
                remote.cmd_test(ns)
            return seen[-1]

        full = go(["--profile", "release"], {"MCR_HEAVY_CLASS": ""})
        self.assertIn('J=$(( $(nproc) / 2 ))', full)
        self.assertIn('-j "$J" --report', full)
        land = go(["--profile", "release"], {"MCR_HEAVY_CLASS": "0"})  # the land lane shares the cores too (2026-11-23)
        self.assertIn('-j "$J" --report', land)
        for args in (["-k", "x"], ["-j", "5"]):
            body = go(args, {"MCR_HEAVY_CLASS": ""})
            self.assertNotIn('-j "$J"', body)
            self.assertIn("CARGO_BUILD_JOBS=$(( J < 8 ? J : 8 ))", body)  # cargo is capped by the share in every test job

    def test_slot_cores_split_the_vm_over_its_heavy_slots(self):
        self.assertEqual([remote.slot_cores(n, s) for n, s in ((16, 1), (32, 2), (16, 2), (4, 1), (4, 2), (2, 1), (8, 0))],
                         [16, 16, 8, 4, 4, 4, 8])
        self.assertEqual((remote.vm_slots("ovh"), remote.vm_jobs("ovh"), remote.vm_jobs("civo")), (2, 8, 8))
        # light-job count: the cargo -j of all the slots together stays within 1.25 x the cores
        for vm, nproc in (("ovh", 32), ("civo", 16)):
            self.assertLessEqual(remote.vm_slots(vm) * remote.vm_jobs(vm), 1.25 * nproc)

    def test_the_shell_share_matches_slot_cores(self):
        import subprocess
        bash = next((b for b in ("C:/Program Files/Git/bin/bash.exe", "/usr/bin/bash") if os.path.exists(b)), None)
        if not bash:
            self.skipTest("no bash")
        for nproc, slots in ((32, 2), (16, 1), (16, 2), (4, 2), (2, 1)):
            out = subprocess.run([bash, "-c", f"nproc() {{ echo {nproc}; }}; {remote.share_sh(slots)}echo $J"], capture_output=True, text=True, check=True).stdout
            self.assertEqual(int(out), remote.slot_cores(nproc, slots), (nproc, slots))

    def test_an_id_already_in_use_fails_the_start(self):
        failed = mock.Mock(returncode=1, stdout=b"", stderr=b"mkdir: cannot create directory: File exists\n")
        with mock.patch.object(remote, "overlay_mode", return_value="0"), \
                mock.patch.object(remote.subprocess, "run", return_value=failed), self.assertRaises(SystemExit):
            remote.start_job("gcp", "test", "s-x", "f" * 40, self.BODY)

    def test_generated_job_script_is_valid_bash(self):
        import os
        import subprocess
        bash = next((b for b in ("C:/Program Files/Git/bin/bash.exe", "/usr/bin/bash") if os.path.exists(b)), None)
        if not bash:
            self.skipTest("no bash")
        _, ssh = self._start_twice()
        script = ssh.call_args.kwargs["stdin"]
        with tempfile.TemporaryDirectory() as td:
            path = Path(td) / "job.sh"
            path.write_bytes(script)
            p = subprocess.run([bash, "-n", path.as_posix()], capture_output=True, timeout=60)
        self.assertEqual(p.returncode, 0, p.stderr.decode(errors="replace"))


class VmFetch(unittest.TestCase):
    """The VM-side bundle fetch runs under the repo's flock: parallel syncs share the branch refs. No VM touched."""

    def test_fetch_is_serialised_by_the_flock(self):
        spec = "+refs/heads/main:refs/pc/branch-main +refs/pc/abc-1-000001:refs/pc/abc-1-000001"
        with mock.patch.object(remote, "ssh", return_value=(0, b"", b"")) as ssh:
            remote.fetch_on_vm("aws", "mcrs-aws-x.bundle", spec)
        cmd = ssh.call_args.args[1]
        self.assertIn(f"flock ~/mc-rs/.git/{remote.FETCH_LOCK} git fetch -q /tmp/mcrs-aws-x.bundle {spec}", cmd)
        self.assertTrue(cmd.endswith("&& rm -f /tmp/mcrs-aws-x.bundle"))
        self.assertLess(cmd.index("flock"), cmd.index("git fetch"))


class LoadAware(unittest.TestCase):
    """--vm auto ranks by queue and load (compute-efficiency.md item 1), the disk only gates."""
    GOLD = ("gcp", "oracle")

    def setUp(self):  # "gcp" / "oracle" are two generic VMs of 2 slots here: no overflow tiers (OverflowOrder below tests those)
        for patch in (mock.patch.dict(remote.VMS, {"oracle": dict(remote.VMS["oracle"], slots=2, jobs=10)}),
                      mock.patch.object(remote, "AUTO_TIER", {})):
            patch.start()
            self.addCleanup(patch.stop)

    def p(self, free_gb, jobs=0, load=0.0, cores=16, target=False, pending=0):
        return {"free": free_gb * GB, "goldens": 544, "target": target, "jobs": jobs, "pending": pending, "load": load, "cores": cores}

    def pick(self, probes, goldens=True):
        return remote.choose_vm(probes, 10, goldens, candidates=("gcp", "oracle"), goldens_vms=self.GOLD)

    def test_probe_script_reports_load_cores_and_testpar_jobs(self):
        self.assertIn("/proc/loadavg", remote.PROBE_SH)
        self.assertIn("nproc", remote.PROBE_SH)
        self.assertIn("^python3 -I tools/scripts/testpar.py --root", remote.PROBE_SH)  # anchored: the bash -c wrapper does not count
        self.assertEqual(remote.parse_load("GOLDENS 3\nLOAD 66.5 16 24\nDIR 1 x"), {"load": 66.5, "cores": 16, "tp": 24})
        self.assertEqual(remote.parse_load("GOLDENS 3\nLOAD 1.0 0 0"), {"load": 1.0, "cores": 1, "tp": 0})
        self.assertEqual(remote.parse_load("nothing"), {})
        self.assertEqual(remote.parse_load("LOAD 1.0 16"), {})

    def test_the_idle_vm_wins_over_the_one_with_more_free_disk(self):
        vm, reason, _ = self.pick({"gcp": self.p(400, jobs=24, load=66), "oracle": self.p(100, jobs=1, load=0.3, cores=20)})
        self.assertEqual((vm, reason), ("oracle", "least loaded"))

    def test_load_breaks_a_tie_and_disk_breaks_the_last_tie(self):
        self.assertEqual(self.pick({"gcp": self.p(400, load=30), "oracle": self.p(100, load=2, cores=20)})[0], "oracle")
        self.assertEqual(self.pick({"gcp": self.p(400), "oracle": self.p(100, cores=16)})[:2], ("gcp", "most free space"))

    def test_disk_is_a_gate_not_a_rank(self):
        # the idle VM has no room for a new 75 GB target: the loaded one takes the job
        self.assertEqual(self.pick({"gcp": self.p(400, jobs=24, load=66), "oracle": self.p(30)})[0], "gcp")
        # a job whose dir is already there needs only its estimate
        self.assertEqual(self.pick({"gcp": self.p(400, jobs=8), "oracle": self.p(30, target=True)})[0], "oracle")

    def test_pending_bookings_count_as_queue(self):
        self.assertEqual(self.pick({"gcp": self.p(400, jobs=1), "oracle": self.p(100, jobs=0, pending=3)})[0], "gcp")

    def test_the_held_target_stays_unless_its_slots_are_busy_and_another_vm_is_free(self):
        def held(jobs, other=1):  # gcp has 2 slots: jobs 1 = 0.5 per slot (free), 2 = 1.0 (busy); oracle (2 slots here) other jobs
            return {"gcp": self.p(400, jobs=jobs, target=True), "oracle": self.p(100, jobs=other)}
        self.assertEqual(self.pick(held(1))[:2], ("gcp", "holds this checkout's target dir"))  # a free slot: stay
        self.assertEqual(self.pick(held(20, other=2))[:2], ("gcp", "holds this checkout's target dir"))  # busy, but the other is busy too: stay
        vm, _, notes = self.pick(held(2))  # busy slot, oracle's free: move, say so
        self.assertEqual(vm, "oracle")
        self.assertTrue(any("moving" in n for n in notes), notes)

    def test_a_dead_vm_leaves_the_other(self):
        self.assertEqual(self.pick({"gcp": None, "oracle": self.p(100, jobs=9)})[0], "oracle")
        self.assertIsNone(self.pick({"gcp": None, "oracle": None})[0])

    def test_pending_jobs_window(self):
        b = [{"vm": "a", "t": 990}, {"vm": "a", "t": 700}, {"vm": "b", "t": 990}, {"vm": "a", "t": 880}, "junk"]
        self.assertEqual(remote.pending_jobs(b, "a", 950, 1000), 1)  # 880 is older than the probe by more than BOOKING_SEEN_S
        self.assertEqual(remote.pending_jobs(b, "a", 1000, 1000), 1)  # 880 is 120 s before the probe: the probe saw it
        self.assertEqual(remote.pending_jobs(b, "a", 1000, 1500), 0)  # all older than the booking TTL

    def test_slot_and_job_constants_per_vm(self):
        self.assertEqual((remote.vm_slots("gcp"), remote.vm_jobs("gcp")), (2, 8))
        self.assertEqual((remote.vm_slots("oracle"), remote.vm_jobs("oracle")), (2, 10))
        self.assertEqual((remote.vm_slots("azure"), remote.vm_jobs("azure")), (remote.DEFAULT_SLOTS, remote.DEFAULT_JOBS))
        body = remote.clippy_body("s-agent-x", remote.clippy_passes(["mc-core"], True), remote.vm_jobs("oracle"))
        self.assertIn("CARGO_BUILD_JOBS=10;", body)
        self.assertIn("CARGO_BUILD_JOBS=8;", remote.clippy_body("s-agent-x", remote.clippy_passes(["mc-core"], True)))

    def test_resolve_books_the_job_and_the_next_choice_sees_it(self):
        td = tempfile.TemporaryDirectory()
        self.addCleanup(td.cleanup)
        now = time.time()
        table = {"gcp": {"free": 400 * GB, "total": 0, "goldens": 544, "dirs": {}, "tp": 0, "load": 0.5, "cores": 16, "probe_t": now},
                 "oracle": {"free": 400 * GB, "total": 0, "goldens": 544, "dirs": {}, "tp": 1, "load": 0.5, "cores": 20, "probe_t": now}}
        with mock.patch.object(remote, "AUTO_VMS", ("gcp", "oracle")), mock.patch.object(remote, "GOLDENS_VMS", ("gcp", "oracle")), \
                mock.patch.object(remote, "PROBE_FILE", Path(td.name) / "probe.json"), \
                mock.patch.object(remote, "gc_agent_dirs", lambda vm, free, root=None: free), \
                mock.patch.object(remote, "probe_vm", side_effect=lambda vm, n: table[vm]):
            picks = [remote.resolve_vm("auto", f"s-agent-{i}", "test", 10, True) for i in range(4)]
        # gcp 0 jobs, oracle 1: gcp, then (0.5 vs 0.5, load/core 0.03 vs 0.025) oracle, then gcp, oracle: the jobs alternate
        self.assertEqual(picks, ["gcp", "oracle", "gcp", "oracle"])


class OverflowOrder(unittest.TestCase):
    """`--vm auto` with the production lists (2026-11-23): civo first, oracle when civo's heavy slot is taken; the small akamai (4x
    slower) takes light jobs first and a heavy job only when both big VMs are taken and its target dir for the agent is warm there."""

    def pr(self, civo=0, oracle=0, akamai=0, held=None, ovh=None, **free):
        """Probes of civo, oracle, akamai (jobs given), plus ovh when `ovh` (its jobs) is given: otherwise ovh does not answer."""
        def one(vm, jobs):
            return {"free": free.get(vm, 100) * GB, "goldens": 1165, "target": vm == held, "jobs": jobs, "load": 0.0, "cores": 16}
        out = {"civo": one("civo", civo), "oracle": one("oracle", oracle), "akamai": one("akamai", akamai)}
        if ovh is not None:
            out["ovh"] = one("ovh", ovh)
        return out

    def pick(self, probes, goldens=True, size=remote.HEAVY, last_vm=None):
        return remote.choose_vm(probes, 10, goldens, size=size, last_vm=last_vm)

    def test_civo_first_when_its_slot_is_free(self):
        self.assertEqual(self.pick(self.pr())[0], "civo")
        self.assertEqual(self.pick(self.pr(), goldens=False)[0], "civo")

    def test_oracle_when_civo_is_taken(self):
        self.assertEqual(self.pick(self.pr(civo=1))[0], "oracle")
        self.assertEqual(self.pick(self.pr(civo=5))[0], "oracle")

    def test_ovh_is_second_big_then_oracle_then_akamai(self):
        # ovh has 2 slots: 1 job = 0.5 per slot (a free slot), 2 jobs = taken
        self.assertEqual(self.pick(self.pr(ovh=0))[0], "civo")
        self.assertEqual(self.pick(self.pr(civo=1, ovh=1))[0], "ovh")  # before oracle
        self.assertEqual(self.pick(self.pr(civo=1, ovh=2))[0], "oracle")
        self.assertEqual(self.pick(self.pr(civo=1, ovh=2, oracle=1, held="akamai"))[0], "akamai")  # all big full, warm akamai
        self.assertEqual(self.pick(self.pr(civo=1, ovh=2, oracle=1))[0], "civo")  # all full, cold akamai: a big queue
        self.assertEqual(self.pick(self.pr(ovh=0), size=remote.LIGHT)[0], "akamai")

    def test_a_heavy_job_never_goes_to_a_cold_akamai_while_a_big_vm_qualifies(self):
        self.assertEqual(self.pick(self.pr(civo=1, oracle=1))[0], "civo")  # both full: the shorter big queue, not the 4-vCPU box
        self.assertEqual(self.pick(self.pr(civo=3, oracle=1, akamai=0))[0], "oracle")

    def test_a_heavy_job_falls_back_to_a_warm_akamai_when_both_big_vms_are_full(self):
        self.assertEqual(self.pick(self.pr(civo=1, oracle=1, held="akamai"))[0], "akamai")
        self.assertEqual(self.pick(self.pr(civo=1, oracle=1, akamai=1, held="akamai"))[0], "akamai")  # affinity, all busy
        self.assertEqual(self.pick(self.pr(civo=0, oracle=1, held="akamai"))[0], "civo")  # a big slot is free: not akamai

    def test_all_taken_ranks_by_weighted_queue(self):
        self.assertEqual(self.pick(self.pr(civo=2, oracle=3, akamai=1))[0], "civo")
        self.assertEqual(self.pick(self.pr(civo=9, oracle=9, akamai=1, held="akamai"))[0], "akamai")  # warm and all busy: stay

    def test_light_jobs_prefer_a_free_akamai(self):
        self.assertEqual(self.pick(self.pr(), size=remote.LIGHT)[0], "akamai")
        self.assertEqual(self.pick(self.pr(akamai=1), size=remote.LIGHT)[0], "civo")  # akamai's slot is taken
        self.assertEqual(self.pick(self.pr(civo=1, akamai=1), size=remote.LIGHT)[0], "oracle")

    def test_a_k_filtered_job_is_light_only_on_a_warm_target(self):
        self.assertEqual(self.pick(self.pr(), size=remote.LIGHT_WARM)[0], "civo")  # cold akamai: not light there
        self.assertEqual(self.pick(self.pr(held="akamai"), size=remote.LIGHT_WARM)[0], "akamai")

    def test_job_size_classes(self):
        self.assertEqual(remote.job_size([]), remote.HEAVY)  # a workspace job
        self.assertEqual([remote.job_size(["mc-settings"]), remote.job_size(["mc-core", "mc-server"])], [remote.LIGHT] * 2)
        self.assertEqual(remote.job_size(["mc-core", "mc-server", "mc-net"]), remote.HEAVY)
        for big in ("client", "render-vk", "render-gl"):
            self.assertEqual(remote.job_size(["mc-core", big]), remote.HEAVY)
        self.assertEqual(remote.job_size([], ["oracle_x"]), remote.LIGHT_WARM)
        self.assertEqual(remote.test_size(["--profile", "release", "-p", "mc-settings"]), remote.LIGHT)
        self.assertEqual(remote.test_size(["--profile", "release", "-k", "a", "-k", "b"]), remote.LIGHT_WARM)
        self.assertEqual(remote.test_size(["--profile", "release"]), remote.HEAVY)

    def test_vms_without_room_or_answer_are_skipped(self):
        pr = self.pr()
        pr["civo"] = None  # civo down: oracle
        self.assertEqual(self.pick(pr)[0], "oracle")
        pr["oracle"] = None  # only a cold akamai is left: a heavy job waits (no VM), a light one runs there
        self.assertIsNone(self.pick(pr)[0])
        self.assertEqual(self.pick(pr, size=remote.LIGHT)[0], "akamai")
        pr = self.pr()
        pr["civo"]["free"] = 1 * GB  # no room for the job: oracle
        self.assertEqual(self.pick(pr)[0], "oracle")

    def test_affinity_stays_on_the_warm_vm_unless_its_slot_is_busy_and_another_is_idle(self):
        self.assertEqual(self.pick(self.pr(held="oracle"))[:2], ("oracle", "holds this checkout's target dir"))  # civo is free too: stay
        vm, _, notes = self.pick(self.pr(civo=0, oracle=1, held="oracle"))  # busy + civo idle: move
        self.assertEqual(vm, "civo")
        self.assertTrue(any("moving" in n for n in notes), notes)
        self.assertEqual(self.pick(self.pr(civo=1, oracle=1, held="oracle"))[0], "oracle")  # busy, nobody idle: stay

    def test_the_last_vm_breaks_a_tie(self):
        self.assertEqual(self.pick(self.pr(), last_vm="civo")[0], "civo")
        pr = self.pr(civo=1, oracle=1)  # both taken, same rank: the one this agent used last
        self.assertEqual(self.pick(pr, last_vm="oracle")[0], "oracle")
        self.assertEqual(self.pick(pr, last_vm="civo")[0], "civo")

    def test_resolve_records_the_last_vm_per_agent(self):
        td = tempfile.TemporaryDirectory()
        self.addCleanup(td.cleanup)
        now = time.time()
        table = {v: {"free": 400 * GB, "total": 0, "goldens": 1165, "dirs": {}, "tp": 0, "load": 0.5, "cores": 16, "probe_t": now}
                 for v in ("civo", "ovh", "oracle", "akamai")}
        with mock.patch.object(remote, "PROBE_FILE", Path(td.name) / "probe.json"), \
                mock.patch.object(remote, "gc_agent_dirs", lambda vm, free, root=None: free), \
                mock.patch.object(remote, "probe_vm", side_effect=lambda vm, n: table[vm]):
            heavy = remote.resolve_vm("auto", "s-agent-a", "test", 10, True)
            light = remote.resolve_vm("auto", "s-agent-b", "test", 10, True, size=remote.LIGHT)
            last = remote.load_cache()["last_vm"]
        self.assertEqual((heavy, light), ("civo", "akamai"))
        self.assertEqual(last, {"s-agent-a": "civo", "s-agent-b": "akamai"})

    def test_ovh_is_a_big_vm_whose_slots_are_one_number(self):
        self.assertIn("ovh", remote.AUTO_VMS)
        self.assertIn("ovh", remote.GOLDENS_VMS)
        self.assertFalse(remote.vm_small("ovh"))
        self.assertTrue(remote.vm_small("akamai") and not remote.vm_small("civo"))
        self.assertEqual((remote.VMS["ovh"]["slots"], remote.OVH_SLOTS), (2, 2))  # 2 at 32 vCPU
        self.assertEqual((remote.VMS["ovh"]["user"], remote.VMS["ovh"]["key"]), ("ubuntu", "~/.ssh/ovh_build"))
        with mock.patch.dict(remote.VMS, {"ovh": dict(remote.VMS["ovh"], host="")}), self.assertRaises(SystemExit):  # a row without a host refuses ssh
            remote._ssh_base("ovh")

    def test_overflow_pool_names(self):
        self.assertEqual(remote.overflow_pool(["civo", "oracle", "akamai"], self.pr(civo=1)), ["oracle"])
        self.assertEqual(remote.overflow_pool([], {}), [])


class VmAuto(unittest.TestCase):
    """--vm auto (choose_vm), the new-target guard, the probe cache and the bookings: mocked df / ssh output, no VM touched."""

    def setUp(self):
        td = tempfile.TemporaryDirectory()
        self.addCleanup(td.cleanup)
        # the logic under test takes two candidates: named here, not the Oracle-only production lists (see OracleOnly)
        for p in (mock.patch.object(remote, "PROBE_FILE", Path(td.name) / "probe.json"),
        mock.patch.object(remote, "gc_agent_dirs", lambda vm, free, root=None: free),  # no VM touched: the GC is tested apart
                  mock.patch.object(remote, "AUTO_VMS", ("azure", "oracle")),
                  mock.patch.object(remote, "GOLDENS_VMS", ("azure",))):
            p.start()
            self.addCleanup(p.stop)
        self.probe_file = remote.PROBE_FILE

    def pr(self, free_gb, goldens=666, target=False):
        return {"free": free_gb * GB, "goldens": goldens, "target": target}

    def probes_for(self, aws_free, oracle_free, aws_dirs=None):
        """probe_vm stand-in: df free per VM (GB), the dirs of aws, no golden check."""
        table = {"azure": {"free": aws_free * GB, "total": 0, "goldens": 666, "dirs": aws_dirs or {}},
                 "oracle": {"free": oracle_free * GB, "total": 0, "goldens": 544, "dirs": {}}}
        return mock.patch.object(remote, "probe_vm", side_effect=lambda vm, now: table[vm])

    def test_golden_job_goes_to_a_vm_with_every_golden(self):
        probes = {"azure": self.pr(100), "oracle": self.pr(150, goldens=544)}
        vm, reason, notes = remote.choose_vm(probes, 10, True)
        self.assertEqual(vm, "azure")
        self.assertTrue(any(n.startswith("oracle:") and "out" in n and "goldens" in n for n in notes), notes)

    def test_golden_free_job_prefers_oracle(self):
        probes = {"azure": self.pr(300), "oracle": self.pr(100, goldens=544)}
        self.assertEqual(remote.choose_vm(probes, 10, False)[0], "oracle")

    def test_checkout_stays_where_its_target_dir_is(self):
        probes = {"azure": self.pr(40, target=True), "oracle": self.pr(150, goldens=544)}
        self.assertEqual(remote.choose_vm(probes, 10, False)[:2], ("azure", "holds this checkout's target dir"))
        probes = {"azure": self.pr(300), "oracle": self.pr(60, goldens=544, target=True)}
        self.assertEqual(remote.choose_vm(probes, 10, True)[0], "azure")  # oracle has no golden set: aws, its target does not count

    def test_new_target_needs_the_floor_but_an_existing_one_does_not(self):
        probes = {"azure": self.pr(100), "oracle": self.pr(20)}  # oracle: 20 GB free, no target there yet
        self.assertEqual(remote.choose_vm(probes, 10, False)[0], "azure")
        probes["oracle"] = self.pr(20, target=True)  # its target dir exists: the floor does not apply
        self.assertEqual(remote.choose_vm(probes, 10, False)[0], "oracle")

    def test_job_needs_its_estimate_free(self):
        self.assertIsNone(remote.choose_vm({"azure": self.pr(5), "oracle": None}, 10, False)[0])

    def test_unreachable_vm_is_skipped_and_noted(self):
        vm, _, notes = remote.choose_vm({"azure": None, "oracle": self.pr(100, goldens=544)}, 10, False)
        self.assertEqual(vm, "oracle")
        self.assertIn("azure: does not answer", notes)

    def test_nothing_qualifies_and_force_skips_only_the_floors(self):
        probes = {"azure": self.pr(5), "oracle": self.pr(12, goldens=20)}
        self.assertIsNone(remote.choose_vm(probes, 10, False)[0])
        self.assertEqual(remote.choose_vm(probes, 10, False, force=True)[0], "oracle")  # the floors are off: no-golden job, oracle first
        self.assertIsNone(remote.choose_vm({"azure": None, "oracle": self.pr(60, goldens=544)}, 10, True, force=True)[0])  # goldens still required

    def test_clippy_target_needs_only_its_own_room(self):
        probes = {"azure": self.pr(12), "oracle": None}  # 12 GB: a clippy target (7 GB + 5 GB headroom) fits, a test one does not
        self.assertEqual(remote.choose_vm(probes, 10, False, kind="clippy")[0], "azure")
        self.assertIsNone(remote.choose_vm(probes, 10, False, kind="test")[0])

    def test_new_target_verdict(self):
        self.assertEqual(remote.new_target_verdict(40 * GB, True), (True, ""))
        ok, text = remote.new_target_verdict(20 * GB, False)
        self.assertFalse(ok)
        self.assertIn("needs 75 GB", text)
        self.assertTrue(remote.new_target_verdict(20 * GB, False, "test", force=True)[0])
        self.assertTrue(remote.new_target_verdict(75 * GB, False)[0])

    def test_probe_is_cached_for_the_ttl(self):
        out = f"GOLDENS 666\nFilesystem 1-blocks Used Available Use% Mounted on\n/dev/root {290 * GB} {252 * GB} {38 * GB} 87% /\n".encode()
        with mock.patch.object(remote, "ssh", return_value=(0, out, b"")) as ssh:
            p = remote.probe_vm("azure", 1000)
            self.assertEqual(p["goldens"], 666)
            self.assertEqual(p["free"], 38 * GB)
            remote.probe_vm("azure", 1030)
            self.assertEqual(ssh.call_count, 1)
            remote.probe_vm("azure", 1061)
            self.assertEqual(ssh.call_count, 2)

    def test_probe_reads_the_target_dir_sizes(self):
        out = (f"GOLDENS 1\n/dev/root {290 * GB} {252 * GB} {38 * GB} 87% /\nDIR {31 * 1024 * 1024} target-s-x\n"
               f"DIR 4 target-s-x-clippy\n").encode()
        with mock.patch.object(remote, "ssh", return_value=(0, out, b"")):
            p = remote.probe_vm("azure", 1000)
        self.assertEqual(p["dirs"], {"target-s-x": 31 * GB, "target-s-x-clippy": 4 * 1024})
        self.assertEqual(p["free"], 38 * GB)

    def test_unreachable_probe_is_none(self):
        with mock.patch.object(remote, "ssh", return_value=(255, b"", b"")):
            self.assertIsNone(remote.probe_vm("oracle", 1000))

    def test_explicit_vm_refuses_a_new_target_under_the_floor(self):
        with mock.patch.object(remote, "disk_guard"), \
                mock.patch.object(remote, "probe_vm", return_value={"free": 10 * GB, "total": 0, "goldens": 0, "dirs": {}}):
            with self.assertRaises(SystemExit) as cm:
                remote.resolve_vm("oracle", "s-agent-x", "test", 10, True, False, False)
            self.assertIn("needs 75 GB", str(cm.exception))
            self.assertEqual(remote.resolve_vm("oracle", "s-agent-x", "test", 10, True, True, False), "oracle")

    def test_auto_books_a_new_target_and_the_booking_is_seen_by_the_next_choice(self):
        with self.probes_for(90, 20):
            self.assertEqual(remote.resolve_vm("auto", "s-agent-x", "test", 10, True), "azure")
            self.assertTrue(self.probe_file.exists())
            # aws: 90 - 70 booked = 20 GB free after bookings, under the 75 GB a new test target needs: no VM qualifies
            with self.assertRaises(SystemExit) as cm:
                remote.resolve_vm("auto", "s-agent-y", "test", 10, True)
            self.assertIn("no VM qualifies", str(cm.exception))

    def test_one_checkout_books_once_per_kind_and_VM(self):
        with self.probes_for(90, 20):
            self.assertEqual(remote.resolve_vm("auto", "s-agent-x", "test", 10, True), "azure")
            # tests-plain of the same preland run: its checkout's booking is on aws, so aws is held for it and nothing stacks
            self.assertEqual(remote.resolve_vm("auto", "s-agent-x", "test", 10, False), "azure")
            self.assertEqual(len(json.loads(self.probe_file.read_text(encoding="utf-8"))["reserve"]), 1)

    def test_booking_shrinks_as_the_dir_fills_and_unseen_ones_lapse(self):
        now = time.time()
        booked = {"vm": "azure", "t": now - 100, "key": "s-agent-x:test", "gb": 70, "dirs": ["target-s-agent-x"]}
        self.probe_file.write_text(json.dumps({"reserve": [booked]}), encoding="utf-8")
        # 20 GB already written by the build: 50 GB still to come; the new target books 1.3 x the biggest agent dir there (26 GB),
        # so it needs 31 GB: 130 - 50 = 80 free is enough, 80 - 50 = 30 is not
        with self.probes_for(130, 20, aws_dirs={"target-s-agent-x": 20 * GB}):
            self.assertEqual(remote.resolve_vm("auto", "s-agent-y", "test", 10, True), "azure")
        self.probe_file.write_text(json.dumps({"reserve": [booked]}), encoding="utf-8")
        with self.probes_for(80, 20, aws_dirs={"target-s-agent-x": 20 * GB}):  # 80 - 50 = 30 < 31: refused
            with self.assertRaises(SystemExit):
                remote.resolve_vm("auto", "s-agent-y", "test", 10, True)
        # a booking whose dir never appeared lapses after RESERVE_TTL_S: the 70 GB stop counting
        stale = dict(booked, t=now - remote.RESERVE_TTL_S - 100)
        self.probe_file.write_text(json.dumps({"reserve": [stale]}), encoding="utf-8")
        with self.probes_for(90, 20):
            self.assertEqual(remote.resolve_vm("auto", "s-agent-y", "test", 10, True), "azure")

    def test_booking_is_measured_from_the_vm_target_dirs(self):
        with self.probes_for(300, 20, aws_dirs={"target-s-agent-big": 40 * GB, "target-s-agent-big-clippy": 90 * GB}):
            self.assertEqual(remote.resolve_vm("auto", "s-agent-x", "test", 10, True), "azure")
        b = json.loads(self.probe_file.read_text(encoding="utf-8"))["reserve"][0]
        self.assertEqual(b["gb"], 52)  # 1.3 x 40 GB: the clippy dir does not count
        self.assertEqual(remote.new_target_gb("test", {}), 70)  # nothing to measure: the cold constant
        self.assertEqual(remote.new_target_gb("test", {"target-s-agent-a": 2 * GB}), remote.MIN_TEST_TARGET_GB)
        self.assertEqual(remote.new_target_gb("clippy", {"target-s-agent-a": 50 * GB}), 7)

    def test_a_small_measured_booking_lets_a_small_vm_take_a_test_target(self):
        # oracle 40 GB free: refused at the constant 70 GB, fine once the agent dirs there are small (debug 0 era)
        probes = {"azure": None, "oracle": dict(self.pr(40, goldens=666), new_gb=15)}
        self.assertEqual(remote.choose_vm(probes, 10, True, goldens_vms=("azure", "oracle"))[0], "oracle")
        probes["oracle"]["new_gb"] = 70
        self.assertIsNone(remote.choose_vm(probes, 10, True, goldens_vms=("azure", "oracle"))[0])

    def test_dry_run_books_nothing(self):
        with mock.patch.object(remote, "probe_vm", return_value={"free": 60 * GB, "total": 0, "goldens": 544, "dirs": {}}):
            self.assertEqual(remote.resolve_vm("auto", "s-agent-x", "clippy", 10, False, False, True), "oracle")
        self.assertFalse(self.probe_file.exists())

    def test_stale_lock_is_taken_over_and_released(self):
        lock = self.probe_file.with_name(self.probe_file.name + ".lock")
        lock.write_text("crashed", encoding="utf-8")
        old = time.time() - remote.LOCK_STALE_S - 30
        os.utime(lock, (old, old))
        with remote.cache_lock():
            self.assertTrue(lock.exists())
        self.assertFalse(lock.exists())

    def test_clean_agent_removes_only_this_checkouts_target_dirs(self):
        import argparse
        with mock.patch.object(remote, "ssh", return_value=(0, b"removed x\n", b"")) as ssh, \
                mock.patch.object(remote, "disk_line", return_value="[remote] aws FREE DISK"), \
                mock.patch.object(remote, "snapname_for_cwd", return_value="s-agent-abc"):
            self.assertEqual(remote.cmd_clean_agent(argparse.Namespace(vm="aws")), 0)
        body = ssh.call_args.kwargs["stdin"].decode()
        self.assertTrue(body.startswith("NAME=s-agent-abc\n"))
        self.assertIn('"target-$NAME"-*', body)
        self.assertIn("in_use", body)

    def test_auto_is_refused_for_other_commands(self):
        with self.assertRaises(SystemExit):
            remote.main(["capture", "--vm", "auto", "suite"])


class OracleOnly(unittest.TestCase):
    """The configuration since AWS was shut down (2026-10-28): Azure (default) and Oracle are the --vm auto candidates and
    both hold the goldens. Probes are mocked: no VM touched."""

    def setUp(self):
        td = tempfile.TemporaryDirectory()
        self.addCleanup(td.cleanup)
        p = mock.patch.object(remote, "PROBE_FILE", Path(td.name) / "probe.json")
        p.start()
        self.addCleanup(p.stop)
        g = mock.patch.object(remote, "gc_agent_dirs", lambda vm, free, root=None: free)  # no VM touched
        g.start()
        self.addCleanup(g.stop)

    def test_defaults_name_civo_gcp_retired(self):
        self.assertEqual(remote.DEFAULT_VM, "civo")
        self.assertEqual(remote.AUTO_VMS, ("civo", "ovh", "oracle", "akamai"))  # overflow order
        self.assertEqual(remote.GOLDENS_VMS, ("oracle", "civo", "ovh", "akamai"))
        self.assertEqual([remote.vm_tier(v) for v in remote.AUTO_VMS], [0, 1, 2, 3])
        self.assertEqual((remote.vm_slots("ovh"), remote.vm_jobs("ovh"), remote.vm_floor_gb("ovh")), (2, 8, 40))
        self.assertEqual((remote.vm_slots("oracle"), remote.vm_jobs("oracle"), remote.vm_floor_gb("oracle")), (1, 10, 25))
        self.assertEqual((remote.vm_slots("akamai"), remote.vm_jobs("akamai"), remote.vm_floor_gb("akamai"), remote.vm_weight("akamai")), (1, 3, 10, 4))
        self.assertEqual((remote.VMS["akamai"]["user"], remote.VMS["akamai"]["key"]), ("mcrs", "~/.ssh/akamai_build"))
        self.assertIn("gcp", remote.VMS)  # still named: its draining jobs attach and status
        self.assertNotIn("gcp", remote.RETIRED_VMS)  # a retired name refuses every ssh from its day, which would stop the draining jobs
        self.assertEqual((remote.vm_slots("civo"), remote.vm_jobs("civo"), remote.vm_floor_gb("civo")), (1, 8, 40))
        self.assertEqual((remote.vm_slots("aws"), remote.vm_jobs("aws"), remote.vm_floor_gb("aws")), (1, 6, 40))
        self.assertEqual(remote.VMS["gcp"]["user"], "mc-rs-gcp")

    def test_ibm_is_retired_from_auto_and_refuses_from_its_deletion_day(self):
        self.assertNotIn("ibm", remote.AUTO_VMS)
        self.assertNotIn("ibm", remote.GOLDENS_VMS)
        self.assertIsNone(remote.retired_message("ibm", today="2026-11-19"))  # explicit --vm ibm works until the deletion
        self.assertIn("retired", remote.retired_message("ibm", today="2026-11-20"))
        self.assertIsNone(remote.retired_message("gcp", today="2030-01-01"))

    def test_auto_never_probes_ibm_even_when_ibm_has_the_most_room(self):
        seen = []

        def probe(vm, now):
            seen.append(vm)
            return {"free": 500 * GB if vm == "ibm" else 300 * GB, "total": 0, "goldens": 544, "dirs": {}}
        with mock.patch.object(remote, "probe_vm", side_effect=probe), mock.patch.object(remote, "AUTO_VMS", ("gcp",)), \
                mock.patch.object(remote, "GOLDENS_VMS", ("gcp",)):
            self.assertEqual(remote.resolve_vm("auto", "s-agent-x", "test", 10, True, False, True), "gcp")
        self.assertEqual(seen, ["gcp"])

    def test_auto_probes_both_and_takes_the_one_with_room(self):
        seen = []

        def probe(vm, now):
            seen.append(vm)
            return {"free": 400 * GB if vm == "gcp" else 60 * GB, "total": 0, "goldens": 544, "dirs": {}}
        with mock.patch.object(remote, "probe_vm", side_effect=probe), mock.patch.object(remote, "AUTO_VMS", ("gcp", "civo")), \
                mock.patch.object(remote, "GOLDENS_VMS", ("gcp", "civo")):  # two candidates named here (production: civo only)
            self.assertEqual(remote.resolve_vm("auto", "s-agent-x", "test", 10, True, False, True), "gcp")
        self.assertEqual(seen, ["gcp", "civo"])

    def test_auto_refuses_when_no_vm_has_room(self):
        with mock.patch.object(remote, "probe_vm", return_value={"free": 5 * GB, "total": 0, "goldens": 544, "dirs": {}}):
            with self.assertRaises(SystemExit) as cm:
                remote.resolve_vm("auto", "s-agent-x", "test", 10, True, False, True)
        self.assertIn("no VM qualifies", str(cm.exception))


def load_tests(loader, tests, ignore):
    tests.addTests(doctest.DocTestSuite(remote))
    return tests


def gc_entry(name, idle, gb, busy=False):
    return {"name": name, "idle": idle, "bytes": gb * remote.GB, "in_use": busy}


class BranchDirsAndGc(unittest.TestCase):
    """The VM dirs of a landed branch (exact names) and the free-space GC pick (pure: no ssh)."""
    NAMES = ["s-agent-ab", "s-agent-ab12", "target-s-agent-ab", "target-s-agent-ab-clippy", "target-s-agent-ab-clippy-perf",
             "target-s-agent-ab12", "s-Minecraft_Rewrite", "target-s-Minecraft_Rewrite", "target-verify"]

    def test_a_landed_branch_takes_only_its_own_snapshot_and_targets(self):
        self.assertEqual(remote.branch_vm_dirs(self.NAMES, ["worktree-agent-ab"]),
                         ["s-agent-ab", "target-s-agent-ab", "target-s-agent-ab-clippy", "target-s-agent-ab-clippy-perf"])
        self.assertEqual(remote.branch_vm_dirs(self.NAMES, ["worktree-agent-ab12"]), ["s-agent-ab12", "target-s-agent-ab12"])
        self.assertEqual(remote.branch_vm_dirs(self.NAMES, ["main", "feature-x", "worktree-"]), [])

    def test_gc_skips_live_busy_recent_protected_and_non_agent_dirs(self):
        entries = [gc_entry("s-agent-old", 900, 20), gc_entry("target-s-agent-old", 900, 30), gc_entry("s-agent-live", 900, 20),
                   gc_entry("s-agent-busy", 900, 20, True), gc_entry("s-agent-new", 20, 20), gc_entry("s-agent-ov", 900, 20),
                   gc_entry("target0", 900, 20)]
        plan = remote.gc_plan(entries, 10 * remote.GB, {"live"}, {"s-agent-ov"}, target=200 * remote.GB)
        self.assertEqual(plan, [("s-agent-old", 20 * remote.GB), ("target-s-agent-old", 30 * remote.GB)])

    def test_gc_oldest_first_until_the_target(self):
        entries = [gc_entry("s-agent-a", 400, 50), gc_entry("s-agent-b", 900, 30), gc_entry("s-agent-c", 500, 40)]
        self.assertEqual([n for n, _ in remote.gc_plan(entries, 10 * remote.GB, set(), target=60 * remote.GB)],
                         ["s-agent-b", "s-agent-c"])
        self.assertEqual(remote.gc_plan(entries, 130 * remote.GB, set(), target=120 * remote.GB), [])  # enough free already

    def test_gc_needs_thirty_idle_minutes(self):
        self.assertEqual(remote.gc_plan([gc_entry("s-agent-x", 29, 5)], 0, set()), [])
        self.assertEqual([n for n, _ in remote.gc_plan([gc_entry("s-agent-x", 30, 5)], 0, set())], ["s-agent-x"])

    def test_guard_numbers_2026_11_10(self):
        self.assertEqual((remote.NEW_TARGET_GB["test"], remote.GC_TRIGGER_GB, remote.GC_TARGET_GB), (70, 150, 220))


class SummaryMode(unittest.TestCase):
    """--summary (2026-11-10): the full log goes to a file, only failures and result lines are printed."""
    LOG = (
        "   Compiling mc-core v0.1.0\nwarning: unused import\n"
        "running 3 tests\ntest a ... ok\ntest b ... FAILED\ntest c ... ok\n\n"
        "failures:\n\n---- b stdout ----\nthread 'b' panicked at src/x.rs:1:1:\nboom\n\nfailures:\n    b\n\n"
        "test result: FAILED. 2 passed; 1 failed; 0 ignored\n"
        "test result: ok. 0 passed; 0 failed; 0 ignored\n"
        "[remote] gcp job x (abc)\n")

    def run_filter(self, text, chunk=7):
        f = remote.SummaryFilter()
        out = []
        for i in range(0, len(text), chunk):  # arbitrary chunk boundaries: partial lines must be carried
            out += f.feed(text[i:i + chunk])
        out += f.feed("", final=True)
        return out, f

    def test_drops_progress_and_ok_lines_keeps_the_failure(self):
        out, _ = self.run_filter(self.LOG)
        joined = "\n".join(out)
        self.assertNotIn("Compiling", joined)
        self.assertNotIn("test a ... ok", joined)
        self.assertNotIn("0 passed", joined)
        for want in ("test b ... FAILED", "---- b stdout ----", "boom", "test result: FAILED. 2 passed", "[remote] gcp job x"):
            self.assertIn(want, joined)

    def test_clean_run_is_a_few_lines(self):
        log = "".join(f"test t{i} ... ok\n" for i in range(500)) + "test result: ok. 500 passed; 0 failed\n"
        out, _ = self.run_filter(log, chunk=1000)
        self.assertEqual(out, ["test result: ok. 500 passed; 0 failed"])

    def test_compiler_error_has_context(self):
        log = "error[E0425]: cannot find value\n" + "".join(f"  line {i}\n" for i in range(1000))
        out, _ = self.run_filter(log, chunk=4096)
        self.assertEqual(out[0], "error[E0425]: cannot find value")
        self.assertEqual(len(out), 1 + remote.SUMMARY_CONTEXT)

    def test_follow_writes_the_full_log_and_prints_the_summary(self):
        td = tempfile.TemporaryDirectory()
        self.addCleanup(td.cleanup)
        reply = b"DONE 0\n" + self.LOG.encode()
        buf = io.StringIO()
        with mock.patch.object(remote, "SUMMARY", True), mock.patch.object(remote, "REPORTS", Path(td.name)), \
                mock.patch.object(remote, "ssh", return_value=(0, reply, b"")), mock.patch("sys.stdout", buf):
            rc = remote.follow("gcp", "job-1")
        self.assertEqual(rc, 0)
        self.assertEqual((Path(td.name) / "job-1.log").read_text(), self.LOG)
        out = buf.getvalue()
        self.assertIn("job-1.log", out)
        self.assertIn("boom", out)
        self.assertNotIn("Compiling", out)

    def test_main_strips_the_flag(self):
        with mock.patch.object(remote, "cmd_status", return_value=0) as st, mock.patch.dict(os.environ, {"MCR_SUMMARY": ""}):
            remote.main(["status", "--summary"])
            self.assertTrue(remote.SUMMARY)
        remote.SUMMARY = False
        self.assertTrue(st.called)


class FakeClock:
    """Stands in for the time module inside remote: sleep() advances the clock, nothing really waits."""

    def __init__(self):
        self.t = 1000.0

    def time(self):
        return self.t

    def sleep(self, s):
        self.t += s


class FakeVm:
    """A fake ssh: answers each poll with the next scripted reply (the last one repeats) and counts the polls."""

    def __init__(self, *replies):
        self.replies = list(replies)
        self.calls = 0

    def __call__(self, vm, cmd, **kw):
        self.calls += 1
        out = self.replies[0] if len(self.replies) == 1 else self.replies.pop(0)
        return 0, out, b""


class JobWait(unittest.TestCase):
    """The waiter of a VM job (remote.follow): the `done` marker ends it; a dead job (no process in its dir and no marker for
    JOB_DEAD_GRACE_S) stops it with exit 1; a live job is never called dead. 2026-11-10: three waiters hung ~4 h after
    their jobs had ended with ENOSPC (no `done` marker, no process). Fake ssh and fake clock: nothing real waits."""

    def setUp(self):
        self.clock = FakeClock()
        p = mock.patch.object(remote, "time", self.clock)
        p.start()
        self.addCleanup(p.stop)

    def follow(self, *replies, **kw):
        vm = FakeVm(*replies)
        with mock.patch.object(remote, "ssh", vm), mock.patch("sys.stdout", io.StringIO()) as buf:
            rc = remote.follow("gcp", "job-1", **kw)
        return rc, vm.calls, buf.getvalue()

    def test_reply_parse(self):
        self.assertEqual(remote.parse_poll(b"DONE 0\nx"), ("done", "0", b"x"))
        self.assertEqual(remote.parse_poll(b"DONE \n"), ("done", "", b""))
        self.assertEqual(remote.parse_poll(b"RUN 1\n"), ("run", True, b""))
        self.assertEqual(remote.parse_poll(b"RUN 0\nab"), ("run", False, b"ab"))
        self.assertEqual(remote.parse_poll(b"nope\n"), ("unknown", None, b""))
        self.assertEqual([remote.exit_code(t) for t in ("", " 7 ", "junk", "-1", "0")], [1, 7, 1, -1, 0])

    def test_done_marker_ends_the_wait_at_once(self):
        rc, calls, out = self.follow(b"DONE 3\nlast line\n")
        self.assertEqual((rc, calls), (3, 1))
        self.assertIn("last line", out)

    def test_empty_done_marker_is_exit_1(self):
        rc, _, out = self.follow(b"DONE \n")
        self.assertEqual(rc, 1)
        self.assertIn("done marker is empty", out)

    def test_dead_job_exits_1_after_the_grace_with_its_log_tail(self):
        rc, calls, out = self.follow(b"RUN 0\n", b"RUN 0\n", b"RUN 0\nthe tail line\n")
        self.assertEqual(rc, 1)
        self.assertIn("is DEAD", out)
        self.assertIn("the tail line", out)
        elapsed = self.clock.t - 1000.0
        self.assertTrue(remote.JOB_DEAD_GRACE_S <= elapsed < remote.JOB_DEAD_GRACE_S + 16, elapsed)

    def test_dead_grace_is_a_parameter(self):
        rc, calls, _ = self.follow(b"RUN 0\n", dead_grace=20)
        self.assertEqual(rc, 1)
        self.assertLessEqual(calls, 5)

    def test_a_live_job_is_never_called_dead(self):
        rc, calls, _ = self.follow(*([b"RUN 1\n"] * 100 + [b"DONE 0\n"]))
        self.assertEqual(rc, 0)
        self.assertEqual(calls, 101)

    def test_a_process_seen_again_restarts_the_grace(self):
        # 30 polls without a process (232 s), one with a process, 30 without: only the reset keeps it from being dead
        rc, _, _ = self.follow(*([b"RUN 0\n"] * 30 + [b"RUN 1\n"] + [b"RUN 0\n"] * 30 + [b"DONE 0\n"]))
        self.assertEqual(rc, 0)

    def test_done_is_read_even_after_a_long_quiet_spell(self):
        rc, _, _ = self.follow(*([b"RUN 0\n"] * 20 + [b"DONE 0\n"]))
        self.assertEqual(rc, 0)

    def test_unknown_reply_is_not_taken_for_dead(self):
        with self.assertRaises(SystemExit) as cm:
            self.follow(b"junk\n", max_wait=0)
        self.assertIn("WATCHDOG", str(cm.exception))

    def _bash(self):
        bash = next((b for b in ("C:/Program Files/Git/bin/bash.exe", "/usr/bin/bash") if os.path.exists(b)), None)
        if not bash:
            self.skipTest("no bash")
        return bash

    def _run_poll(self, job_files, off=0):
        """Runs the real poll command in bash against a fake job dir ($HOME/mcwt/jobs/job-1 holding `job_files`)."""
        import subprocess
        bash = self._bash()
        td = tempfile.TemporaryDirectory()
        self.addCleanup(td.cleanup)
        home = Path(td.name)
        d = home / "mcwt" / "jobs" / "job-1"
        d.mkdir(parents=True)
        for name, text in job_files.items():
            (d / name).write_bytes(text)
        env = {"HOME": home.as_posix(), "PATH": os.pathsep.join([str(Path(bash).parent), "/usr/bin", "/bin"])}
        p = subprocess.run([bash, "-c", remote.poll_cmd("job-1", off)], env=env, capture_output=True, timeout=60)
        self.assertEqual(p.returncode, 0, p.stderr.decode(errors="replace"))
        return remote.parse_poll(p.stdout)

    def test_poll_command_reads_the_done_marker_and_the_log_from_an_offset(self):
        state, value, chunk = self._run_poll({"done": b"0\n", "log": b"abc\nxyz\n"}, off=4)
        self.assertEqual((state, value, chunk), ("done", "0", b"xyz\n"))

    def test_poll_command_without_a_marker_and_without_a_process_says_run_0(self):
        if os.name == "nt":
            self.skipTest("the poll's /proc scan walks every msys process of the PC (> 60 s with hundreds of them); the poll runs on the Linux VMs")
        state, value, chunk = self._run_poll({"log": b"abc\n"})
        self.assertEqual((state, value, chunk), ("run", False, b"abc\n"))

    def test_poll_command_with_an_empty_marker(self):
        state, value, _ = self._run_poll({"done": b""})
        self.assertEqual((state, value), ("done", ""))


class CacheLockContention(unittest.TestCase):
    """cache_lock / load_cache / save_cache under contention (2026-11-12: ~25 agents failed on the probe-cache lock instead of
    waiting): a held lock is waited for, a stale one taken over, a torn file re-read, concurrent writers lose no update."""

    def setUp(self):
        td = tempfile.TemporaryDirectory()
        self.addCleanup(td.cleanup)
        self.dir = Path(td.name)
        for p in (mock.patch.object(remote, "PROBE_FILE", self.dir / "probe.json"),
                  mock.patch.object(remote, "LOCK_STALE_S", 120)):
            p.start()
            self.addCleanup(p.stop)
        self.lock = remote.PROBE_FILE.with_name(remote.PROBE_FILE.name + ".lock")

    def test_held_lock_is_waited_for_then_taken(self):
        self.lock.write_text("x", encoding="utf-8")
        sleeps = []
        clock = [1000.0]

        def fake_sleep(s):
            sleeps.append(s)
            clock[0] += 3
            if len(sleeps) == 4:
                self.lock.unlink()

        with mock.patch.object(remote.time, "time", lambda: clock[0]), mock.patch.object(remote.time, "sleep", fake_sleep), \
                mock.patch.object(remote, "_lock_stale", lambda p: False):
            with remote.cache_lock() as got:
                self.assertTrue(got)
                self.assertTrue(self.lock.exists())
        self.assertEqual(len(sleeps), 4)
        self.assertFalse(self.lock.exists())

    def test_timeout_goes_on_without_the_lock_and_leaves_the_holders_lock_alone(self):
        self.lock.write_text("x", encoding="utf-8")
        clock = [0.0]

        def fake_sleep(s):
            clock[0] += 5

        with mock.patch.object(remote.time, "time", lambda: clock[0]), mock.patch.object(remote.time, "sleep", fake_sleep), \
                mock.patch.object(remote, "_lock_stale", lambda p: False):
            with remote.cache_lock() as got:
                self.assertFalse(got)  # no SystemExit: the caller proceeds with what it has
        self.assertGreaterEqual(clock[0], remote.LOCK_WAIT_S)
        self.assertLess(clock[0], remote.LOCK_WAIT_S + 10)
        self.assertEqual(self.lock.read_text(encoding="utf-8"), "x")  # not removed by the one that gave up

    def test_lock_of_a_dead_holder_is_broken_at_once(self):
        self.lock.write_text(f"999999 {time.time():.0f} tok", encoding="utf-8")  # fresh, but its pid is gone
        with mock.patch.object(remote.worktree, "pid_alive", lambda pid: False), \
                mock.patch.object(remote.time, "sleep", lambda s: self.fail("a dead holder's lock must not be waited for")):
            with remote.cache_lock() as got:
                self.assertTrue(got)
        self.assertFalse(self.lock.exists())

    def test_lock_of_a_live_holder_is_kept_until_it_is_old(self):
        self.lock.write_text(f"4242 {time.time():.0f} tok", encoding="utf-8")
        with mock.patch.object(remote.worktree, "pid_alive", lambda pid: True):
            self.assertFalse(remote._lock_stale(self.lock))
            old = time.time() - remote.LOCK_STALE_S - 5  # a hung holder (a lock is held for milliseconds) is robbed by age
            os.utime(self.lock, (old, old))
            self.assertTrue(remote._lock_stale(self.lock))

    def test_a_broken_lock_is_not_removed_by_its_old_holder(self):
        with remote.cache_lock() as got:
            self.assertTrue(got)
            self.lock.write_text("1 2 someone-elses-token", encoding="utf-8")  # a waiter broke ours; another job holds now
        self.assertEqual(self.lock.read_text(encoding="utf-8"), "1 2 someone-elses-token")

    def test_unusable_lock_dir_is_not_an_error(self):
        blocker = self.dir / "file"
        blocker.write_text("x", encoding="utf-8")
        with mock.patch.object(remote, "PROBE_FILE", blocker / "sub" / "probe.json"):
            with remote.cache_lock() as got:
                self.assertFalse(got)

    def test_update_cache_is_skipped_not_failed_when_the_lock_stays_busy(self):
        self.lock.write_text("x", encoding="utf-8")
        clock = [0.0]
        with mock.patch.object(remote.time, "time", lambda: clock[0]), \
                mock.patch.object(remote.time, "sleep", lambda s: clock.__setitem__(0, clock[0] + 2)), \
                mock.patch.object(remote, "_lock_stale", lambda p: False):
            self.assertFalse(remote.update_cache(lambda c: c.update(n=1)))
        self.assertFalse(remote.PROBE_FILE.exists())

    def test_readers_never_take_the_lock_and_see_whole_files_during_writes(self):
        import threading
        self.lock.write_text("held-by-a-hung-job", encoding="utf-8")  # a held lock does not block load_cache
        remote.save_cache({"n": 0})
        stop = threading.Event()
        seen = []

        def reader():
            while not stop.is_set():
                seen.append(remote.load_cache())

        def writer():
            for i in range(1, 40):
                remote.save_cache({"n": i, "pad": "x" * 2000})

        rt = threading.Thread(target=reader)
        rt.start()
        wt = threading.Thread(target=writer)
        wt.start()
        wt.join()
        stop.set()
        rt.join()
        self.assertTrue(seen and all("n" in c for c in seen))  # never a {} from a torn read, never blocked

    def test_backoff_grows_has_jitter_and_is_capped(self):
        vals = [remote._backoff(n) for n in range(30)]
        self.assertTrue(all(0.05 <= v <= 3.0 for v in vals))
        self.assertGreater(len({round(remote._backoff(5), 6) for _ in range(20)}), 1)  # jitter

    def test_stale_lock_takeover_does_not_remove_a_live_lock(self):
        self.lock.write_text("live", encoding="utf-8")  # fresh: a waiter that thought it stale must put it back
        remote._take_over_stale(self.lock)
        self.assertTrue(self.lock.exists())
        self.assertEqual(self.lock.read_text(encoding="utf-8"), "live")
        self.assertEqual([p.name for p in self.dir.iterdir() if ".stale." in p.name], [])
        old = time.time() - remote.LOCK_STALE_S - 5
        os.utime(self.lock, (old, old))
        remote._take_over_stale(self.lock)
        self.assertFalse(self.lock.exists())
        remote._take_over_stale(self.lock)  # already gone: no error

    def test_torn_file_is_reread_until_whole(self):
        remote.PROBE_FILE.write_text('{"probes": {"a": ', encoding="utf-8")
        calls = []

        def fake_sleep(s):
            calls.append(s)
            if len(calls) == 2:
                remote.PROBE_FILE.write_text('{"jobs": [1]}', encoding="utf-8")

        with mock.patch.object(remote.time, "sleep", fake_sleep):
            self.assertEqual(remote.load_cache(), {"jobs": [1]})
        self.assertEqual(len(calls), 2)

    def test_absent_file_is_empty_at_once_and_a_permanently_torn_one_after_the_retry_window(self):
        with mock.patch.object(remote.time, "sleep", lambda s: self.fail("absent file must not wait")):
            self.assertEqual(remote.load_cache(), {})
        remote.PROBE_FILE.write_text("{nope", encoding="utf-8")
        clock = [0.0]
        with mock.patch.object(remote.time, "time", lambda: clock[0]), \
                mock.patch.object(remote.time, "sleep", lambda s: clock.__setitem__(0, clock[0] + 4)):
            self.assertEqual(remote.load_cache(), {})

    def test_refused_replace_is_retried(self):
        real = os.replace
        n = [0]

        def flaky(a, b):
            n[0] += 1
            if n[0] < 3:
                raise PermissionError("in use")
            return real(a, b)

        with mock.patch.object(remote.os, "replace", flaky), mock.patch.object(remote.time, "sleep", lambda s: None):
            remote.save_cache({"jobs": [2]})
        self.assertEqual(json.loads(remote.PROBE_FILE.read_text(encoding="utf-8")), {"jobs": [2]})

    def test_concurrent_threads_lose_no_update(self):
        import threading
        errors = []

        def work():
            try:
                for _ in range(5):
                    with remote.cache_lock():
                        c = remote.load_cache()
                        c["n"] = c.get("n", 0) + 1
                        remote.save_cache(c)
            except BaseException as e:  # noqa: BLE001
                errors.append(e)

        ths = [threading.Thread(target=work) for _ in range(6)]
        for t in ths:
            t.start()
        for t in ths:
            t.join()
        self.assertEqual(errors, [])
        self.assertEqual(remote.load_cache()["n"], 30)
        self.assertFalse(self.lock.exists())

    def test_concurrent_processes_lose_no_update(self):
        import subprocess
        code = ("import sys, json; from pathlib import Path; sys.path.insert(0, sys.argv[1]); import remote; "
                "remote.PROBE_FILE = Path(sys.argv[2])\n"
                "for _ in range(4):\n"
                "    with remote.cache_lock():\n"
                "        c = remote.load_cache(); c['n'] = c.get('n', 0) + 1; remote.save_cache(c)\n")
        scripts = str(Path(__file__).resolve().parent)
        procs = [subprocess.Popen([sys.executable, "-I", "-c", code, scripts, str(remote.PROBE_FILE)]) for _ in range(4)]
        self.assertEqual([p.wait(timeout=120) for p in procs], [0, 0, 0, 0])
        self.assertEqual(remote.load_cache()["n"], 16)


class ProbeAllDeadVm(unittest.TestCase):
    """probe_all / probe_vm: a dead or hung VM cannot stall the others or the lock."""

    def setUp(self):
        td = tempfile.TemporaryDirectory()
        self.addCleanup(td.cleanup)
        p = mock.patch.object(remote, "PROBE_FILE", Path(td.name) / "probe.json")
        p.start()
        self.addCleanup(p.stop)

    GOOD = {"free": 300 * GB, "total": 0, "goldens": 544, "dirs": {}}

    def test_vms_are_probed_in_parallel(self):
        def slow(vm, now):
            time.sleep(0.4)
            return dict(self.GOOD)

        with mock.patch.object(remote, "probe_vm", slow):
            t0 = time.time()
            out = remote.probe_all(("a", "b", "c"), 1000)
        self.assertLess(time.time() - t0, 0.9)  # serial would be 1.2 s
        self.assertEqual(set(out), {"a", "b", "c"})
        self.assertTrue(all(out.values()))

    def test_a_hung_vm_counts_as_none_after_the_deadline_and_the_rest_answers(self):
        import threading
        release = threading.Event()
        self.addCleanup(release.set)

        def probe(vm, now):
            if vm == "dead":
                release.wait(10)
                return dict(self.GOOD)
            return dict(self.GOOD)

        with mock.patch.object(remote, "probe_vm", probe):
            t0 = time.time()
            out = remote.probe_all(("civo", "dead"), 1000, wait_s=0.3)
        self.assertLess(time.time() - t0, 2)
        self.assertIsNotNone(out["civo"])
        self.assertIsNone(out["dead"])

    def test_a_raising_probe_is_none_not_an_error(self):
        def probe(vm, now):
            if vm == "bad":
                raise ValueError("boom")
            return dict(self.GOOD)

        with mock.patch.object(remote, "probe_vm", probe):
            out = remote.probe_all(("civo", "bad"), 1000)
        self.assertEqual((out["bad"], out["civo"] is not None), (None, True))

    def test_probe_ssh_is_short_and_single_shot_for_the_dead(self):
        with mock.patch.object(remote, "ssh", return_value=(255, b"", b"")) as ssh:
            self.assertIsNone(remote.probe_vm("aws", 1000))
        kw = ssh.call_args.kwargs
        self.assertEqual((kw["connect_timeout"], kw["timeout"]), (remote.PROBE_CONNECT_S, remote.PROBE_SSH_TIMEOUT_S))
        self.assertLessEqual(kw["retries"], 2)

    def test_ssh_does_not_sleep_after_its_last_attempt(self):
        with mock.patch.object(remote.subprocess, "run", return_value=subprocess.CompletedProcess([], 255, b"", b"x")), \
                mock.patch.object(remote.time, "sleep") as sleep:
            self.assertEqual(remote.ssh("civo", "true", check=False, retries=2)[0], 255)
        self.assertEqual(sleep.call_count, 1)

    def test_probe_is_returned_when_the_cache_write_lock_is_busy(self):
        out = f"GOLDENS 5\n/dev/root {290 * GB} {252 * GB} {38 * GB} 87% /\n".encode()
        lock = remote.PROBE_FILE.with_name(remote.PROBE_FILE.name + ".lock")
        lock.write_text("x", encoding="utf-8")
        clock = [1000.0]
        with mock.patch.object(remote, "ssh", return_value=(0, out, b"")), \
                mock.patch.object(remote.time, "time", lambda: clock[0]), \
                mock.patch.object(remote.time, "sleep", lambda s: clock.__setitem__(0, clock[0] + 2)), \
                mock.patch.object(remote, "_lock_stale", lambda p: False):
            p = remote.probe_vm("civo", 1000)
        self.assertEqual(p["goldens"], 5)  # no failure: the answer is used, only the write-back is skipped
        self.assertFalse(remote.PROBE_FILE.exists())

    def test_resolve_once_survives_a_busy_lock_and_a_dead_vm(self):
        lock = remote.PROBE_FILE.with_name(remote.PROBE_FILE.name + ".lock")
        lock.write_text("x", encoding="utf-8")  # a hung holder, live pid unknown, not yet old
        table = {"civo": dict(self.GOOD, probe_t=1000), "aws": None}
        clock = [1000.0]
        with mock.patch.object(remote, "AUTO_VMS", ("civo", "aws")), mock.patch.object(remote, "GOLDENS_VMS", ("civo", "aws")), \
                mock.patch.object(remote, "probe_vm", side_effect=lambda vm, now: table[vm]), \
                mock.patch.object(remote, "gc_agent_dirs", lambda vm, free, root=None: free), \
                mock.patch.object(remote.time, "sleep", lambda s: clock.__setitem__(0, clock[0] + 5)), \
                mock.patch.object(remote.time, "time", lambda: clock[0]), \
                mock.patch.object(remote, "_lock_stale", lambda p: False):
            self.assertEqual(remote.resolve_vm("auto", "s-agent-x", "test", 10, True), "civo")

    def _seed(self, vm, t, **extra):
        e = {"t": t, "free": 40 * GB, "total": 290 * GB, "goldens": 544, "dirs": {"target-s-agent-x": 30 * GB}, **extra}
        remote.PROBE_FILE.write_text(json.dumps({"probes": {vm: e}}), encoding="utf-8")

    def test_probe_script_runs_no_du_on_the_critical_path(self):
        pre = remote.PROBE_SH.split("MCWT_REFRESH_EOF")[0]  # what runs before the detached refresh script (the heredoc)
        self.assertNotIn("du ", pre)
        self.assertIn("MCWT_REFRESH_EOF", remote.PROBE_SH)
        self.assertIn("du -sk", remote.PROBE_REFRESH_SH)  # the sizes come from the background refresh
        self.assertIn("nice -n 19", remote.PROBE_SH)
        self.assertIn("</dev/null &", remote.PROBE_SH)  # detached: the ssh does not wait for it

    def test_probe_parses_with_df_only(self):
        out = f"GOLDENS 544\n/dev/root {290 * GB} {252 * GB} {38 * GB} 87% /\nLOAD 3.0 16 1\n".encode()
        with mock.patch.object(remote, "ssh", return_value=(0, out, b"")):
            p = remote.probe_vm("civo", 1000)
        self.assertEqual((p["free"], p["goldens"], p["dirs"], p["cores"], p["tp"]), (38 * GB, 544, {}, 16, 1))
        self.assertNotIn("stale", p)

    def test_failed_probe_falls_back_to_the_last_known_values(self):
        self._seed("civo", 1000, load=2.0, cores=16, tp=3)
        with mock.patch.object(remote, "ssh", return_value=(255, b"", b"ssh timed out")):
            p = remote.probe_vm("civo", 1000 + remote.PROBE_TTL_S + 5)
        self.assertTrue(p["stale"])
        self.assertEqual((p["free"], p["goldens"], p["dirs"], p["probe_t"], p["tp"]), (40 * GB, 544, {"target-s-agent-x": 30 * GB}, 1000, 3))

    def test_garbled_probe_output_also_falls_back(self):
        self._seed("civo", 1000)
        with mock.patch.object(remote, "ssh", return_value=(0, b"nonsense\n", b"")):
            p = remote.probe_vm("civo", 1000 + remote.PROBE_TTL_S + 5)
        self.assertTrue(p and p["stale"])

    def test_too_old_or_missing_values_are_not_used(self):
        self._seed("civo", 1000)
        with mock.patch.object(remote, "ssh", return_value=(255, b"", b"")):
            self.assertIsNone(remote.probe_vm("civo", 1000 + remote.PROBE_STALE_S + 1))
            self.assertIsNone(remote.probe_vm("aws", 1010))  # never probed
        remote.PROBE_FILE.unlink()
        with mock.patch.object(remote, "ssh", return_value=(255, b"", b"")):
            self.assertIsNone(remote.probe_vm("civo", 1010))  # no cache file at all

    def test_a_slow_probe_does_not_fail_job_admission(self):
        import threading
        self._seed("civo", 1000)
        release = threading.Event()
        self.addCleanup(release.set)
        # the real probe_vm hangs in ssh (a saturated disk); probe_all gives up after wait_s and uses the last known values
        def hang(vm, cmd, **kw):
            release.wait(10)
            return 255, b"", b""

        with mock.patch.object(remote, "ssh", hang):
            t0 = time.time()
            out = remote.probe_all(("civo", "aws"), 1000 + remote.PROBE_TTL_S + 5, wait_s=0.3)
        self.assertLess(time.time() - t0, 3)
        self.assertTrue(out["civo"]["stale"])
        self.assertEqual(out["civo"]["free"], 40 * GB)
        self.assertIsNone(out["aws"])  # nothing known about aws

    def test_resolve_admits_on_a_stale_probe(self):
        self._seed("civo", 1000, free=300 * GB)
        clock = [1000.0 + remote.PROBE_TTL_S + 5]
        with mock.patch.object(remote, "AUTO_VMS", ("civo",)), mock.patch.object(remote, "GOLDENS_VMS", ("civo",)),                 mock.patch.object(remote, "ssh", return_value=(255, b"", b"ssh timed out after 60s")),                 mock.patch.object(remote, "gc_agent_dirs", lambda vm, free, root=None: free),                 mock.patch.object(remote.time, "time", lambda: clock[0]), mock.patch.object(remote.time, "sleep", lambda s: None):
            self.assertEqual(remote.resolve_vm("auto", "s-agent-x", "test", 10, True), "civo")

    def test_no_ssh_runs_under_the_lock(self):
        held = []

        def fake_ssh(vm, cmd, **kw):
            held.append(remote.PROBE_FILE.with_name(remote.PROBE_FILE.name + ".lock").exists())
            return 255, b"", b""

        with mock.patch.object(remote, "AUTO_VMS", ("civo", "aws")), mock.patch.object(remote, "ssh", fake_ssh):
            with self.assertRaises(SystemExit):  # no VM answers: NoRoom, not a lock failure
                remote.resolve_vm("auto", "s-agent-x", "test", 10, True)
        self.assertEqual(held, [False, False])


class SweepStaleArtifacts(unittest.TestCase):
    """The pure selection of the pre-job sweep (stale_hashes, sweep_plan); nothing here touches a VM."""
    OLD = 10 ** 6  # the VM clock; the mtimes below are far older than SWEEP_MIN_AGE_S

    def test_keeps_two_newest_hashes_per_stem(self):
        entries = [("foo-0123456789abcdef", 10), ("foo-fedcba9876543210.d", 30), ("foo-aaaaaaaaaaaaaaaa", 20),
                   ("foo-bbbbbbbbbbbbbbbb.rlib", 5)]
        # the .rlib hash counts in the library group (own 2 newest), so only the bin hash 0123 goes
        self.assertEqual(remote.stale_hashes(entries, self.OLD), {("foo", "0123456789abcdef")})

    def test_hash_mtime_is_its_newest_file(self):
        entries = [("foo-1111111111111111.d", 1), ("foo-1111111111111111", 40), ("foo-2222222222222222", 30),
                   ("foo-3333333333333333", 20)]
        self.assertEqual(remote.stale_hashes(entries, self.OLD), {("foo", "3333333333333333")})

    def test_unhashed_names_and_other_stems_untouched(self):
        entries = [("libx.rlib", 1), ("foo-fingerprint", 2), ("bar-0123456789abcdef", 1), ("bar-fedcba9876543210", 2),
                   ("bar-aaaaaaaaaaaaaaaa", 3), ("baz-cccccccccccccccc", 0)]
        self.assertEqual(remote.stale_hashes(entries, self.OLD), {("bar", "0123456789abcdef")})

    def test_stem_with_hyphens(self):
        entries = [("my-crate-0123456789abcdef", 1), ("my-crate-fedcba9876543210", 2), ("my-crate-aaaaaaaaaaaaaaaa", 3)]
        self.assertEqual(remote.stale_hashes(entries, self.OLD), {("my-crate", "0123456789abcdef")})

    def test_fresh_hash_is_never_stale(self):
        # 3 hashes; the oldest is 5 h old (< 6 h), so a live build's hash survives even beyond the 2 newest
        now = 100000
        entries = [("foo-0123456789abcdef", now - 5 * 3600), ("foo-fedcba9876543210", now - 10),
                   ("foo-aaaaaaaaaaaaaaaa", now - 5)]
        self.assertEqual(remote.stale_hashes(entries, now), set())

    def test_age_boundary_is_six_hours(self):
        now = 100000
        entries = [("foo-0123456789abcdef", now - 6 * 3600), ("foo-fedcba9876543210", now - 1),
                   ("foo-aaaaaaaaaaaaaaaa", now - 2), ("foo-bbbbbbbbbbbbbbbb", now - 6 * 3600 + 1)]
        self.assertEqual(remote.stale_hashes(entries, now), {("foo", "0123456789abcdef")})

    def test_sweep_plan_groups_by_deps_dir_and_drops_units(self):
        text = ("NOW 1000000\n"
                "t/debug/deps/foo-0123456789abcdef\t10\t100\nt/debug/deps/foo-fedcba9876543210\t30\t200\n"
                "t/debug/deps/foo-aaaaaaaaaaaaaaaa\t20\t300\nt/release/deps/foo-0123456789abcdef\t10\t1000\n"
                "t/release/deps/foo-fedcba9876543210\t30\t2000\ngarbage\n")
        paths, total = remote.sweep_plan(text)
        self.assertEqual(total, 100)
        self.assertIn("t/debug/deps/foo-0123456789abcdef", paths)
        self.assertIn("t/debug/.fingerprint/foo-0123456789abcdef", paths)
        self.assertIn("t/debug/build/foo-0123456789abcdef", paths)
        self.assertFalse(any("release" in p or "foo-fedcba" in p for p in paths))

    def test_sweep_plan_unit_names_for_hyphenated_package(self):
        text = ("NOW 1000000\nt/debug/deps/my_crate-0123456789abcdef\t10\t5\n"
                "t/debug/deps/my_crate-fedcba9876543210\t30\t5\nt/debug/deps/my_crate-aaaaaaaaaaaaaaaa\t20\t5\n")
        paths, _ = remote.sweep_plan(text)
        self.assertIn("t/debug/build/my-crate-0123456789abcdef", paths)
        self.assertIn("t/debug/.fingerprint/my-crate-0123456789abcdef", paths)

    def test_sweep_plan_keeps_fresh_hashes_and_units(self):
        now = 1000000
        text = (f"NOW {now}\nt/debug/deps/foo-0123456789abcdef\t{now - 60}\t100\n"
                f"t/debug/deps/foo-fedcba9876543210\t{now - 50}\t200\n"
                f"t/debug/deps/foo-aaaaaaaaaaaaaaaa\t{now - 40}\t300\n")
        self.assertEqual(remote.sweep_plan(text), ([], 0))

    def test_sweep_plan_without_clock_deletes_nothing(self):
        self.assertEqual(remote.sweep_plan("t/debug/deps/foo-0123456789abcdef\t10\t100\n"
                                           "t/debug/deps/foo-fedcba9876543210\t30\t200\n"
                                           "t/debug/deps/foo-aaaaaaaaaaaaaaaa\t20\t300\n"), ([], 0))
        self.assertEqual(remote.sweep_plan(""), ([], 0))

    def test_lib_rlib_rmeta_d_and_bin_names_are_one_hash(self):
        # cargo's names for one hash: libeframe-<h>.rlib / .rmeta, eframe-<h>.d, eframe-<h> (bin); judged ONCE by the newest
        h1, h2, h3 = "1" * 16, "2" * 16, "3" * 16
        entries = [(f"libeframe-{h1}.rlib", 1), (f"libeframe-{h1}.rmeta", 2), (f"eframe-{h1}.d", 90000),  # h1: .d is fresh
                   (f"libeframe-{h2}.rlib", 10), (f"eframe-{h2}.d", 11),
                   (f"libeframe-{h3}.rlib", 20), (f"libeframe-{h3}.rmeta", 21), (f"eframe-{h3}.d", 22)]
        self.assertEqual(remote.stale_hashes(entries, self.OLD), {("eframe", h2)})

    def test_sweep_plan_never_half_deletes_a_hash(self):
        h1, h2, h3 = "a" * 16, "b" * 16, "c" * 16
        files = [(f"libegui_glow-{h1}.rlib", 1), (f"libegui_glow-{h1}.rmeta", 2), (f"egui_glow-{h1}.d", 3),
                 (f"libegui_glow-{h2}.rlib", 20), (f"libegui_glow-{h2}.rmeta", 21), (f"egui_glow-{h2}.d", 22),
                 (f"libegui_glow-{h3}.rlib", 30), (f"libegui_glow-{h3}.rmeta", 31), (f"egui_glow-{h3}.d", 32)]
        text = ("NOW 1000000\n" + "".join(f"t/debug/deps/{n}\t{t}\t10\n" for n, t in files)
                + f"t/debug/.fingerprint/egui-glow-{h1}\t1\t0\nt/debug/.fingerprint/egui-glow-{h2}\t20\t0\n"
                + f"t/debug/build/egui-glow-{h1}\t1\t0\n")
        paths, total = remote.sweep_plan(text)
        self.assertEqual(total, 30)
        for n in (f"libegui_glow-{h1}.rlib", f"libegui_glow-{h1}.rmeta", f"egui_glow-{h1}.d"):
            self.assertIn(f"t/debug/deps/{n}", paths)
        self.assertIn(f"t/debug/.fingerprint/egui-glow-{h1}", paths)
        self.assertIn(f"t/debug/build/egui-glow-{h1}", paths)
        # a kept hash loses nothing: no file, fingerprint or build unit of h2 / h3
        self.assertFalse(any(h2 in p or h3 in p for p in paths))

    def test_sweep_plan_keeps_whole_hash_when_one_file_is_fresh(self):
        h1 = "a" * 16
        files = [(f"libfoo-{h1}.rlib", 1), (f"libfoo-{h1}.rmeta", 2), (f"foo-{h1}.d", 999999),
                 ("libfoo-" + "b" * 16 + ".rlib", 20), ("libfoo-" + "c" * 16 + ".rlib", 30),
                 ("libfoo-" + "d" * 16 + ".rlib", 40)]
        text = "NOW 1000000\n" + "".join(f"t/debug/deps/{n}\t{t}\t10\n" for n, t in files)
        paths, _ = remote.sweep_plan(text)
        self.assertFalse(any(h1 in p for p in paths))
        self.assertTrue(any("b" * 16 in p for p in paths))

    def test_lib_prefix_only_stripped_from_library_artifacts(self):
        self.assertEqual(remote.artifact_key("libc-" + "1" * 16 + ".d")[0], "libc")
        self.assertEqual(remote.artifact_key("liblibc-" + "1" * 16 + ".rlib")[0], "libc")
        self.assertEqual(remote.artifact_key("libfoo_derive-" + "1" * 16 + ".so")[:2], ("foo-derive", "1" * 16))

    def test_no_sweep_env_skips_the_vm(self):
        env = {"MCRS_NO_SWEEP": "1", "MCRS_SWEEP": "1"}
        with mock.patch.dict(os.environ, env, clear=True), mock.patch.object(remote, "ssh") as ssh:
            remote.sweep_target("gcp", "s-x")
        ssh.assert_not_called()

    def test_sweep_is_off_by_default(self):
        with mock.patch.dict(os.environ, {}, clear=True), mock.patch.object(remote, "ssh") as ssh, \
                mock.patch("sys.stdout", new_callable=io.StringIO) as out:
            remote.sweep_target("gcp", "s-x")
        ssh.assert_not_called()
        self.assertEqual(out.getvalue(), "[sweep] off (set MCRS_SWEEP=1)\n")

    def test_sweep_off_when_flag_is_not_one(self):
        with mock.patch.dict(os.environ, {"MCRS_SWEEP": "0"}, clear=True), mock.patch.object(remote, "ssh") as ssh, \
                mock.patch("sys.stdout", new_callable=io.StringIO):
            remote.sweep_target("gcp", "s-x")
        ssh.assert_not_called()

    def test_missing_target_deletes_nothing(self):
        with mock.patch.dict(os.environ, {"MCRS_SWEEP": "1"}, clear=True), \
                mock.patch.object(remote, "ssh", return_value=(0, b"NOW 1\n", b"")) as ssh:
            remote.sweep_target("gcp", "s-x")
        self.assertEqual(ssh.call_count, 1)


if __name__ == "__main__":
    unittest.main()
