"""Unit tests of preland.py (the pure parts: changed files -> crates -> tests, the clippy passes it shares with verify.py,
the np check against a freshly generated table). No VM is touched: python -I tools/scripts/test_preland.py"""
import os
import subprocess
import sys
import tempfile
import unittest
import unittest.mock
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import preland as pl  # noqa: E402
import verify  # noqa: E402


def write(root, rel, text):
    p = Path(root, *rel.split("/"))
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(text, encoding="utf-8", newline="\n")


def crate(root, name, deps=(), dev=(), src="pub fn f() {}\n"):
    d = "".join(f'{n} = {{ path = "../{n}" }}\n' for n in deps)
    dd = "".join(f'{n} = {{ path = "../{n}" }}\n' for n in dev)
    write(root, f"crates/{name}/Cargo.toml",
          f'[package]\nname = "{name}"\nversion = "0.1.0"\n[dependencies]\n{d}[dev-dependencies]\n{dd}')
    write(root, f"crates/{name}/src/lib.rs", src)


def sample_workspace(root):
    """core <- net <- server; client -> server; launcher -> core (and reads client/testdata); tool alone."""
    crate(root, "core")
    crate(root, "net", deps=["core"])
    crate(root, "server", deps=["net"])
    crate(root, "client", deps=["server"])
    crate(root, "launcher", deps=["core"],
          src='const S: &str = include_str!("../../client/testdata/sample-file.txt");\n')
    crate(root, "tool")
    write(root, "crates/client/testdata/sample-file.txt", "x\n")


class Workspace(unittest.TestCase):
    def test_graph_and_closure(self):
        with tempfile.TemporaryDirectory() as root:
            sample_workspace(root)
            ws = pl.load_workspace(root)
            self.assertEqual(sorted(ws), ["client", "core", "launcher", "net", "server", "tool"])
            self.assertEqual(ws["net"]["deps"], {"core"})
            self.assertEqual(pl.reverse_closure({"net"}, ws), {"net", "server", "client"})
            self.assertEqual(pl.reverse_closure({"tool"}, ws), {"tool"})
            self.assertEqual(pl.reverse_closure({"core"}, ws), {"core", "net", "server", "client", "launcher"})

    def test_dev_dependencies_count(self):
        with tempfile.TemporaryDirectory() as root:
            crate(root, "a")
            crate(root, "b", dev=["a"])
            ws = pl.load_workspace(root)
            self.assertEqual(pl.reverse_closure({"a"}, ws), {"a", "b"})

    def test_the_real_workspace_loads(self):
        ws = pl.load_workspace(pl.ROOT)
        self.assertIn("mc-core", ws)
        self.assertIn("mc-core", ws["mc-server"]["deps"])

    def test_crate_of(self):
        ws = {"mc-core": {"dir": "crates/mc-core", "deps": set()}, "mc": {"dir": "crates/mc", "deps": set()}}
        self.assertEqual(pl.crate_of("crates/mc-core/src/a.rs", ws), "mc-core")
        self.assertEqual(pl.crate_of("crates/mc/src/a.rs", ws), "mc")  # not a prefix match on the name
        self.assertIsNone(pl.crate_of("tools/scripts/a.py", ws))


class Plan(unittest.TestCase):
    def setUp(self):
        self.td = tempfile.TemporaryDirectory()
        self.root = self.td.name
        sample_workspace(self.root)
        self.ws = pl.load_workspace(self.root)
        self.scripts = Path(self.root, "tools", "scripts")
        self.scripts.mkdir(parents=True)

    def tearDown(self):
        self.td.cleanup()

    def plan(self, files, forced=(), lock_sel=None):
        return pl.plan(files, self.root, self.ws, self.scripts, forced, lock_sel)

    def test_touched_crate_pulls_in_its_dependents(self):
        p = self.plan(["crates/net/src/lib.rs"])
        self.assertEqual(p["touched"], ["net"])
        self.assertEqual(p["test_crates"], ["client", "net", "server"])
        self.assertTrue(p["rust"])

    def test_changed_sample_file_pulls_in_the_crate_that_reads_it(self):
        # the launcher test include_str!s a file of the client's testdata: changing it must run the launcher too
        p = self.plan(["crates/client/testdata/sample-file.txt"])
        self.assertEqual(p["readers"], {"launcher": ["crates/client/testdata/sample-file.txt"]})
        self.assertIn("launcher", p["test_crates"])
        self.assertTrue(p["rust"])

    def test_docs_and_tools_only_means_no_rust_work(self):
        p = self.plan(["docs/decisions/pending/x.md", "tools/scripts/foo.py", "oracle/suites/worldx.json"])
        self.assertFalse(p["rust"])
        self.assertEqual(p["test_crates"], [])

    def test_workspace_files_select_everything(self):
        p = self.plan(["Cargo.lock"])  # no comparable lock: the whole workspace
        self.assertTrue(p["all"])
        self.assertIsNone(p["test_crates"])
        self.assertEqual(pl.test_args(p, ["release"]), ["--profile", "release"])
        self.assertTrue(self.plan(["Cargo.toml"])["all"])  # the root manifest (profiles, members)
        self.assertTrue(self.plan(["rust-toolchain.toml", "Cargo.lock"], lock_sel={"net"})["all"])  # toolchain = all
        self.assertTrue(self.plan([".cargo/config.toml"])["all"])

    def test_forced_crate(self):
        p = self.plan([], forced=["tool"])
        self.assertEqual(p["test_crates"], ["tool"])
        self.assertTrue(p["rust"])

    def test_test_args(self):
        p = self.plan(["crates/net/src/lib.rs"])
        self.assertEqual(pl.test_args(p, ["checked", "release"]),
                         ["--profile", "checked", "--profile", "release", "-p", "client", "-p", "net", "-p", "server"])

    def test_a_plan_of_bin_only_crates_has_no_doctests(self):
        # (`cargo test --doc -p client` alone is an error: "no library targets found")
        self.assertEqual(pl.test_args({"test_crates": ["client"]}, ["release"]), ["--profile", "release", "-p", "client", "--no-doc"])

    def test_is_data_file(self):
        self.assertTrue(pl.is_data_file("crates/client/testdata/a.txt"))
        self.assertFalse(pl.is_data_file("crates/client/src/a.rs"))
        self.assertFalse(pl.is_data_file("docs/a.txt"))
        self.assertFalse(pl.is_data_file("Cargo.lock"))
        self.assertFalse(pl.is_data_file("README"))  # not inside a directory


def pkg(name, version, deps=(), registry=True):
    """One [[package]] entry of a Cargo.lock (a workspace crate has no source; an external one a registry source)."""
    s = f'[[package]]\nname = "{name}"\nversion = "{version}"\n'
    if registry:
        s += 'source = "registry+https://github.com/rust-lang/crates.io-index"\n'
    if deps:
        s += "dependencies = [\n" + "".join(f' "{d}",\n' for d in deps) + "]\n"
    return s + "\n"


def graph(serde="1.0.1", net_deps=("core", "serde"), extra=()):
    """The Cargo.lock of sample_workspace: net -> core, serde; server -> net; client -> server; launcher -> core; tool alone."""
    return "version = 3\n\n" + "".join([
        pkg("core", "0.1.0", registry=False), pkg("net", "0.1.0", net_deps, registry=False),
        pkg("server", "0.1.0", ["net"], registry=False), pkg("client", "0.1.0", ["server"], registry=False),
        pkg("launcher", "0.1.0", ["core"], registry=False), pkg("tool", "0.1.0", registry=False),
        pkg("serde", serde), *extra])


class LockSelection(unittest.TestCase):
    """Cargo.lock changes: the crates whose resolved dependency graph changed (plus their reverse dependencies)."""

    def setUp(self):
        self.td = tempfile.TemporaryDirectory()
        self.addCleanup(self.td.cleanup)
        self.root = self.td.name
        sample_workspace(self.root)
        self.scripts = Path(self.root, "tools", "scripts")
        self.scripts.mkdir(parents=True)

    def ws(self):
        return pl.load_workspace(self.root)

    def test_new_leaf_crate_selects_only_itself(self):
        crate(self.root, "leaf", deps=["core"])
        ws = self.ws()
        sel = pl.lock_selection(graph(), graph(extra=[pkg("leaf", "0.1.0", ["core"], registry=False)]), ws)
        self.assertEqual(sel, {"leaf"})
        p = pl.plan(["Cargo.lock", "crates/leaf/src/lib.rs"], self.root, ws, self.scripts, (), sel)
        self.assertFalse(p["all"])
        self.assertEqual(p["test_crates"], ["leaf"])
        self.assertTrue(p["rust"])

    def test_new_dependency_in_one_crate_selects_it_and_its_dependents(self):
        ws = self.ws()
        new = graph(net_deps=("core", "serde", "itoa"), extra=[pkg("itoa", "1.0.0")])
        sel = pl.lock_selection(graph(), new, ws)
        self.assertEqual(sel, {"net"})  # the crate whose list changed; the new package has no other user
        p = pl.plan(["Cargo.lock", "crates/net/Cargo.toml"], self.root, ws, self.scripts, (), sel)
        self.assertEqual(p["test_crates"], ["client", "net", "server"])  # plus the reverse dependencies of net

    def test_version_bump_of_shared_dep_selects_everything_that_uses_it(self):
        ws = self.ws()
        sel = pl.lock_selection(graph(), graph(serde="1.0.2"), ws)  # net's own list is unchanged: serde 1.0.1 -> 1.0.2
        self.assertEqual(sel, {"net", "server", "client"})
        self.assertNotIn("core", sel)
        self.assertNotIn("launcher", sel)
        self.assertNotIn("tool", sel)
        p = pl.plan(["Cargo.lock"], self.root, ws, self.scripts, (), sel)
        self.assertEqual(p["test_crates"], ["client", "net", "server"])

    def test_removed_dependency_selects_its_former_users(self):
        ws = self.ws()
        new = graph(net_deps=("core",)).replace(pkg("serde", "1.0.1"), "")
        self.assertEqual(pl.lock_selection(graph(), new, ws), {"net", "server", "client"})

    def test_added_package_nobody_uses_selects_nothing(self):
        ws = self.ws()
        sel = pl.lock_selection(graph(), graph(extra=[pkg("zzz", "2.0.0")]), ws)
        self.assertEqual(sel, set())
        p = pl.plan(["Cargo.lock"], self.root, ws, self.scripts, (), sel)
        self.assertEqual(p["test_crates"], [])
        self.assertFalse(p["rust"])

    def test_unchanged_or_unreadable_lock_is_the_whole_workspace_only_when_unknown(self):
        ws = self.ws()
        self.assertEqual(pl.lock_selection(graph(), graph(), ws), set())  # same graph: nothing to test
        self.assertIsNone(pl.lock_selection(None, graph(), ws))  # the base has no lock (new repository)
        self.assertIsNone(pl.lock_selection(graph(), "this is = not [toml", ws))
        self.assertTrue(pl.plan(["Cargo.lock"], self.root, ws, self.scripts, (), None)["all"])

    def test_lock_selection_of_reads_the_merge_base_and_the_working_copy(self):
        env = {"GIT_AUTHOR_NAME": "t", "GIT_AUTHOR_EMAIL": "t@t", "GIT_COMMITTER_NAME": "t", "GIT_COMMITTER_EMAIL": "t@t"}

        def git(*a):
            subprocess.run(["git", *a], cwd=self.root, check=True, capture_output=True, env={**os.environ, **env})
        git("init", "-q", "-b", "main")
        write(self.root, "Cargo.lock", graph())
        git("add", "-A")
        git("commit", "-q", "-m", "base")
        git("checkout", "-q", "-b", "feature")
        write(self.root, "Cargo.lock", graph(serde="1.0.2"))  # committed on the branch
        git("commit", "-q", "-am", "bump serde")
        write(self.root, "Cargo.lock", graph(serde="1.0.3"))  # and an uncommitted edit: the working copy is what counts
        self.assertEqual(pl.lock_selection_of(self.root, "main", self.ws()), {"net", "server", "client"})

    def test_file_at_outside_git_is_none(self):
        self.assertIsNone(pl.file_at(self.root, "HEAD", "Cargo.lock"))  # no base text: lock_selection -> None (whole)


class PythonTests(unittest.TestCase):
    def test_mapping(self):
        with tempfile.TemporaryDirectory() as d:
            for name, text in {
                "alpha.py": "x = 1\n", "beta.py": "import alpha\n", "gamma.py": "y = 2\n",
                "test_alpha.py": "import alpha\n", "test_beta.py": "import beta\n", "test_gamma.py": "from gamma import y\n",
                "test_data.py": "SAMPLE = 'rust-extensions-sample.txt'\n",
            }.items():
                write(d, name, text)
            f = lambda *fs: pl.python_tests(list(fs), d)  # noqa: E731
            self.assertEqual(f("tools/scripts/gamma.py"), ["test_gamma.py"])
            self.assertEqual(f("tools/scripts/alpha.py"), ["test_alpha.py"])  # test_beta imports beta, not alpha
            self.assertEqual(f("tools/scripts/test_beta.py"), ["test_beta.py"])
            self.assertEqual(f("crates/client/testdata/rust-extensions-sample.txt"), ["test_data.py"])
            self.assertEqual(f("crates/mc-core/src/a.rs"), [])
            self.assertEqual(f("docs/NOT_PORTED.md"), [])


class Parsing(unittest.TestCase):
    def test_failed_lines(self):
        log = "[testpar] ok  1.0s a\nFAIL  2.0s  release  mc-server/x::y\n  [FAIL] other\nnoise\n"
        self.assertEqual(pl.failed_lines(log), ["FAIL  2.0s  release  mc-server/x::y", "[FAIL] other"])
        self.assertEqual(pl.failed_lines("all fine\n"), [])
        hdr = "=== FAILED release mc-core/oracle_bonus::a (x.log)\nFAILED\nfailures:\n=== FAILED checked client/y::b (z.log)\n"
        self.assertEqual(pl.failed_lines(hdr), ["release mc-core/oracle_bonus::a", "checked client/y::b"])

    def test_missing_goldens_names_the_files_once(self):
        log = ("panicked at lib.rs:186:9:\ncannot read golden file U:\\x y\\oracle\\golden\\worldbonus7.golden (The system cannot find "
               "the file specified. (os error 2)). Generate it\ncannot read golden file /a/oracle/golden/b.golden (No such file)\n"
               "cannot read golden file U:\\x y\\oracle\\golden\\worldbonus7.golden (again)\n")
        self.assertEqual(pl.missing_goldens(log), ["worldbonus7.golden", "b.golden"])
        self.assertEqual(pl.missing_goldens("all fine"), [])


class Git(unittest.TestCase):
    def test_changed_files_include_commits_edits_and_new_files(self):
        with tempfile.TemporaryDirectory() as d:
            def g(*a):
                subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@t", *a], cwd=d, check=True, capture_output=True)

            g("init", "-q", "-b", "main")
            write(d, "a.txt", "1\n")
            write(d, "b.txt", "1\n")
            write(d, ".gitignore", "ignored.txt\n")
            g("add", "-A")
            g("commit", "-q", "-m", "base")
            g("checkout", "-q", "-b", "work")
            write(d, "a.txt", "2\n")
            g("commit", "-q", "-am", "committed edit")
            write(d, "b.txt", "2\n")       # uncommitted edit
            write(d, "c.txt", "new\n")     # untracked
            write(d, "ignored.txt", "x\n")  # ignored
            self.assertEqual(pl.changed_files(d, "main"), ["a.txt", "b.txt", "c.txt"])


class NotPorted(unittest.TestCase):
    A_RS = 'pub fn f() { panic!("widget frobnication is not ported"); }\n'

    def test_new_unlisted_site_is_ok_but_stale_note(self):
        with tempfile.TemporaryDirectory() as root:
            write(root, "crates/mc-core/src/a.rs", self.A_RS)
            write(root, "tools/scripts/np_kept.txt", "# none\n")
            ok, text = pl.np_check(root)  # no committed table at all: the coordinator generates it at the land
            self.assertTrue(ok, text)
            self.assertIn("stale", text)

    def test_stale_kept_line_fails(self):
        with tempfile.TemporaryDirectory() as root:
            write(root, "crates/mc-core/src/a.rs", self.A_RS)
            write(root, "tools/scripts/np_kept.txt", "crates/mc-core/src/a.rs:gone for good | a reason | a-note\n")
            ok, text = pl.np_check(root)
            self.assertFalse(ok)
            self.assertIn("matches no site", text)

    def test_malformed_kept_list_fails(self):
        with tempfile.TemporaryDirectory() as root:
            write(root, "crates/mc-core/src/a.rs", self.A_RS)
            write(root, "tools/scripts/np_kept.txt", "not a valid line\n")
            ok, text = pl.np_check(root)
            self.assertFalse(ok)


class SettingsDoc(unittest.TestCase):
    def test_the_committed_settings_reference_matches_the_registry(self):
        ok, text = pl.settings_doc_check()
        self.assertTrue(ok, text)


class SharedClippyPasses(unittest.TestCase):
    def test_perf_pass_has_every_feature_set_the_player_builds_use(self):
        label, args, _ = verify.CLIPPY_PASSES[1]
        feats = args[args.index("--features") + 1].split(",")
        self.assertEqual(feats, ["mc-server/perf-layer", "client/perf-layer", "client/vulkan"])
        for _, a, _ in verify.CLIPPY_PASSES:
            self.assertIn("--all-targets", a)

    def test_remote_clippy_runs_the_same_passes(self):
        text = Path(pl.SCRIPTS, "remote.py").read_text(encoding="utf-8")
        self.assertIn("verify.CLIPPY_PASSES", text)


class RemoteSplit(unittest.TestCase):
    """The test jobs of a plan (golden crates on a VM with the goldens, the rest --no-goldens), the --dry-run plan, and the
    agent target cleanup after the jobs (mocked: no VM, no ssh)."""

    def test_reads_goldens_is_a_text_match_on_the_crate_sources(self):
        with tempfile.TemporaryDirectory() as td:
            crate(td, "core", src="// reads oracle/golden/x.golden\n")
            crate(td, "plain")
            self.assertTrue(pl.reads_goldens("core", td))
            self.assertFalse(pl.reads_goldens("plain", td))

    def test_test_jobs_split_the_crates(self):
        with tempfile.TemporaryDirectory() as td:
            crate(td, "core", src="// oracle/golden\n")
            crate(td, "plain")
            two = False  # a VM without the goldens exists: the golden crates and the rest are two jobs
            self.assertEqual(pl.test_jobs({"test_crates": ["core", "plain"]}, td, two), [(True, ["core"]), (False, ["plain"])])
            self.assertEqual(pl.test_jobs({"test_crates": ["plain"]}, td, two), [(False, ["plain"])])
            self.assertEqual(pl.test_jobs({"test_crates": ["core"]}, td, two), [(True, ["core"])])
            self.assertEqual(pl.test_jobs({"test_crates": None}, td, two), [(True, None)])
            self.assertEqual(pl.test_jobs({"test_crates": []}, td, two), [])
            # every auto VM holds the goldens (today): ONE job, one slot pass
            self.assertEqual(pl.test_jobs({"test_crates": ["core", "plain"]}, td, True), [(True, ["core", "plain"])])
            self.assertEqual(pl.test_jobs({"test_crates": ["plain"]}, td, True), [(True, ["plain"])])
            self.assertEqual(pl.test_jobs({"test_crates": None}, td, True), [(True, None)])
            self.assertEqual(pl.test_jobs({"test_crates": []}, td, True), [])

    def test_one_job_follows_the_golden_vms(self):
        import remote
        with unittest.mock.patch.object(remote, "AUTO_VMS", ("gcp", "oracle")), unittest.mock.patch.object(remote, "GOLDENS_VMS", ("gcp", "oracle")):
            self.assertTrue(pl.one_pass_vms())
        with unittest.mock.patch.object(remote, "AUTO_VMS", ("gcp", "oracle")), unittest.mock.patch.object(remote, "GOLDENS_VMS", ("gcp",)):
            self.assertFalse(pl.one_pass_vms())
        self.assertTrue(pl.one_pass_vms())  # production lists: both VMs hold the goldens

    def test_test_args_take_the_job_crates(self):
        p = {"test_crates": ["core", "plain"]}
        self.assertEqual(pl.test_args(p, ["release"], ["plain"]), ["--profile", "release", "-p", "plain"])
        self.assertEqual(pl.test_args(p, ["release"]), ["--profile", "release", "-p", "core", "-p", "plain"])
        self.assertEqual(pl.test_args({"test_crates": None}, ["checked", "release"]), ["--profile", "checked", "--profile", "release"])

    def test_clean_agent_runs_on_the_vms_the_logs_name_unless_kept(self):
        with tempfile.TemporaryDirectory() as td:
            log = Path(td, "clippy.log")
            log.write_text("[remote] auto -> aws (x)\n[remote] aws job clippy-0101-120000 (abc12345)\n", encoding="utf-8")
            done = subprocess.CompletedProcess([], 0, "[remote] removed target-s-agent-x\n", "")
            with unittest.mock.patch.object(pl.subprocess, "run", return_value=done) as run:
                pl.clean_agent_targets([log], keep=True)
                run.assert_not_called()
                pl.clean_agent_targets([log], keep=False)
            args = run.call_args.args[0]
            self.assertIn("clean-agent", args)
            self.assertEqual(args[args.index("--vm") + 1], "aws")

    def test_failed_preland_keeps_target_dirs_for_an_incremental_rerun(self):
        """main() passes keep=True, failed=True when a part failed: nothing is deleted, the note names clean-agent."""
        import io
        import contextlib
        with tempfile.TemporaryDirectory() as td:
            log = Path(td, "t.log")
            log.write_text("[remote] gcp job test-0101-120000 (abc12345)\n", encoding="utf-8")
            out = io.StringIO()
            with unittest.mock.patch.object(pl.subprocess, "run") as run, contextlib.redirect_stdout(out):
                pl.clean_agent_targets([log], keep=True, failed=True)
            run.assert_not_called()
            self.assertIn("preland failed", out.getvalue())
            self.assertIn("clean-agent", out.getvalue())
        src = Path(pl.__file__).read_text(encoding="utf-8")
        self.assertIn("a.keep or bool(bad)", src)  # the call site: keep on any failed part, delete only on a pass

    def test_remote_plan_puts_dry_run_before_the_separator(self):
        done = subprocess.CompletedProcess([], 0, "[remote] auto -> oracle (x)\n", "")
        with unittest.mock.patch.object(pl.subprocess, "run", return_value=done) as run:
            pl.remote_plan(["test", "--vm", "auto", "--no-goldens", "--", "--profile", "release", "-p", "x"])
        args = run.call_args.args[0]
        self.assertEqual(args[3:], ["test", "--vm", "auto", "--no-goldens", "--dry-run", "--", "--profile", "release", "-p", "x"])



class PcMode(unittest.TestCase):
    """PC mode (--local): mode choice, the one clippy pass over the touched crates, the below-normal priority, the tests of the
    touched crates only (--deps adds the dependents)."""

    def test_mode_resolution_order(self):
        never = lambda: self.fail("the probe must not run")  # noqa: E731
        r = pl.resolve_local
        self.assertEqual(r(True, False, "auto", {}, never), (True, "--local"))
        self.assertEqual(r(True, True, "auto", {}, never), (False, "--remote"))
        self.assertEqual(r(False, False, "oracle", {"MCR_LOCAL": "1"}, never), (False, "--vm oracle"))  # an explicit VM offloads
        self.assertEqual(r(False, False, "auto", {"MCR_LOCAL": "1"}, never), (True, "MCR_LOCAL=1"))
        self.assertEqual(r(False, False, "auto", {}, lambda: False)[0], False)  # never the PC just because no VM answers
        self.assertEqual(r(False, False, "auto", {}, lambda: True)[0], False)
        self.assertEqual(r(False, False, "auto", {"MCR_LOCAL": "0"}, lambda: True)[0], False)

    def test_vm_reachable_survives_a_dead_vm(self):
        import remote
        with unittest.mock.patch.object(remote, "ssh", side_effect=SystemExit("boom")):
            self.assertFalse(pl.vm_reachable(["oracle"]))
        with unittest.mock.patch.object(remote, "ssh", return_value=(255, b"", b"")) as ssh:
            self.assertFalse(pl.vm_reachable(["oracle"]))
            self.assertEqual(ssh.call_args.kwargs["retries"], 1)
        with unittest.mock.patch.object(remote, "ssh", return_value=(0, b"", b"")):
            self.assertTrue(pl.vm_reachable(["oracle"]))
        self.assertFalse(pl.vm_reachable([]))

    def test_vm_clippy_args_quick_is_one_pass_over_the_touched_crates(self):
        p = {"touched": ["mc-core", "client"], "test_crates": ["client", "mc-core", "launcher"]}
        self.assertEqual(pl.remote_clippy_args("gcp", p, True),
                         ["clippy", "--vm", "gcp", "--one-pass", "-p", "mc-core", "-p", "client"])  # touched, not the dependents
        self.assertEqual(pl.remote_clippy_args("gcp", {"touched": [], "test_crates": None}, True),
                         ["clippy", "--vm", "gcp", "--one-pass"])  # whole workspace (root Cargo.toml / toolchain)
        self.assertEqual(pl.remote_clippy_args("gcp", p, True, full_clippy=True), ["clippy", "--vm", "gcp"])  # land.py's check
        self.assertEqual(pl.remote_clippy_args("gcp", p, False), ["clippy", "--vm", "gcp"])  # no --quick: both workspace passes

    def test_clippy_is_one_pass_over_the_touched_crates_with_the_shipped_features(self):
        a = pl.local_clippy_args(["client", "mc-core"])
        self.assertEqual(a[:5], ["clippy", "-p", "client", "-p", "mc-core"])
        self.assertIn("--all-targets", a)
        self.assertEqual(a[a.index("--target-dir") + 1], str(pl.LOCAL_TARGET))
        self.assertEqual(a[-3:], ["--", "-D", "warnings"])
        feats = [a[i + 1] for i, x in enumerate(a) if x == "--features"]
        self.assertEqual(feats, ["client/perf-layer", "client/vulkan"])  # mc-server is not selected: cargo would refuse its flag
        m = pl.local_clippy_args(["mc-server"])
        self.assertEqual([m[i + 1] for i, x in enumerate(m) if x == "--features"], ["mc-server/perf-layer"])
        self.assertEqual([x for x in pl.local_clippy_args(["launcher"]) if x == "--features"], [])
        w = pl.local_clippy_args(None)
        self.assertIn("--workspace", w)
        self.assertEqual([w[i + 1] for i, x in enumerate(w) if x == "--features"], list(verify.PERF_FEATURES))
        self.assertEqual(pl.LOCAL_TARGET.parts[-2:], ("target", "preland"))

    def test_touched_only_unless_deps(self):
        with tempfile.TemporaryDirectory() as root:
            sample_workspace(root)
            ws = pl.load_workspace(root)
            p = pl.plan(["crates/net/src/lib.rs"], root, ws, root)
            self.assertEqual(pl.local_crates(p, False), ["net"])
            self.assertEqual(pl.local_crates(p, True), ["client", "net", "server"])
            self.assertIsNone(pl.local_crates(pl.plan(["Cargo.toml"], root, ws, root), False))  # whole workspace stays whole

    def test_test_command_targets_the_persistent_dir_at_low_priority(self):
        p = {"test_crates": ["core"], "touched": ["core"]}
        cmd = pl.local_test_cmd(p, ["core"], ["release"])
        self.assertEqual(cmd[cmd.index("--target-dir") + 1], str(pl.LOCAL_TARGET))
        self.assertIn("--nice", cmd)
        self.assertEqual(cmd[cmd.index("--profile") + 1], "release")
        self.assertEqual(cmd[-2:], ["-p", "core"])

    def test_run_low_starts_the_child_below_normal(self):
        with tempfile.TemporaryDirectory() as td, unittest.mock.patch.object(pl.subprocess, "run") as run:
            run.return_value = subprocess.CompletedProcess([], 3)
            self.assertEqual(pl.run_low(["x"], Path(td, "l.log")), 3)
            kw = run.call_args.kwargs
            if os.name == "nt":
                self.assertEqual(kw["creationflags"], subprocess.BELOW_NORMAL_PRIORITY_CLASS)
            else:
                self.assertIn("preexec_fn", kw)

    def test_run_local_runs_clippy_then_tests_and_stops_after_a_clippy_failure(self):
        calls = []
        fail_clippy = [False]

        def run_low(cmd, log, env=None):
            calls.append((Path(log).name, env))
            return 1 if "clippy" in Path(log).name and fail_clippy[0] else 0
        with tempfile.TemporaryDirectory() as td, unittest.mock.patch.object(pl, "REPORTS", Path(td)), \
                unittest.mock.patch.object(pl, "LOCAL_TARGET", Path(td, "target", "preland")), \
                unittest.mock.patch.object(pl.testpar, "heavy_slot"), unittest.mock.patch.object(pl, "run_low", run_low):
            p = {"rust": True, "test_crates": ["core"], "touched": ["core"]}
            out = pl.run_local(p, ["core"], ["release"], "t")
            self.assertEqual(sorted(out), ["clippy", "tests"])
            self.assertTrue(out["clippy"][0] and out["tests"][0])
            self.assertEqual(calls[1][1]["MCR_NO_HEAVY_LOCK"], "1")  # the parent holds the heavy slot
            calls.clear()
            fail_clippy[0] = True
            out = pl.run_local(p, ["core"], ["release"], "t")
            self.assertEqual(list(out), ["clippy"])
            self.assertFalse(out["clippy"][0])
            self.assertEqual(len(calls), 1)
            calls.clear()
            self.assertEqual(pl.run_local({"rust": False, "test_crates": [], "touched": []}, [], ["release"], "t"), {})
            self.assertEqual(calls, [])  # nothing touched: nothing runs


class Stamps(unittest.TestCase):
    def repo(self, d):
        def g(*a):
            return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@t", *a], cwd=d, check=True, capture_output=True,
                                  text=True).stdout.strip()
        g("init", "-q", "-b", "main")
        write(d, "a.txt", "1\n")
        g("add", "-A")
        g("commit", "-q", "-m", "base")
        return g

    def test_clean_committed_tree_gets_a_stamp_named_by_its_tree_hash(self):
        with tempfile.TemporaryDirectory() as d, tempfile.TemporaryDirectory() as reports:
            g = self.repo(d)
            tree = g("rev-parse", "HEAD^{tree}")
            self.assertEqual(pl.tree_hash(d), tree)
            self.assertFalse(pl.has_stamp(tree, reports))
            f = pl.write_stamp(d, "mode local", reports)
            self.assertEqual(f, Path(reports, "preland-ok", f"{tree}.txt"))
            self.assertIn(f"tree {tree}", f.read_text(encoding="utf-8"))
            self.assertTrue(pl.has_stamp(tree, reports))
            self.assertFalse(pl.has_stamp(None, reports))
            # a commit that leaves the tree alone keeps the stamp valid; a changed tree does not
            g("commit", "-q", "--allow-empty", "-m", "empty")
            self.assertTrue(pl.has_stamp(pl.tree_hash(d), reports))
            write(d, "a.txt", "2\n")
            g("commit", "-q", "-am", "edit")
            self.assertFalse(pl.has_stamp(pl.tree_hash(d), reports))

    def test_dirty_checkout_gets_no_stamp(self):
        with tempfile.TemporaryDirectory() as d, tempfile.TemporaryDirectory() as reports:
            self.repo(d)
            write(d, "a.txt", "dirty\n")
            self.assertIsNone(pl.tree_hash(d))
            self.assertIsNone(pl.write_stamp(d, "x", reports))
            write(d, "a.txt", "1\n")
            write(d, "new.txt", "untracked\n")
            self.assertIsNone(pl.write_stamp(d, "x", reports))
            self.assertFalse(Path(reports, "preland-ok").exists())

    def test_not_a_repo_has_no_tree(self):
        with tempfile.TemporaryDirectory() as d:
            self.assertIsNone(pl.tree_hash(d))


class VerifyReleaseOnly(unittest.TestCase):
    """verify.py --release-only (land.py --full's default): release profile only, and with --perf-layer no default clippy."""

    def run_verify(self, argv):
        seen = {"testpar": [], "clippy": []}
        patches = [unittest.mock.patch.object(verify.testpar, "main", lambda a: (seen["testpar"].append(a), 0)[1]),
                   unittest.mock.patch.object(verify.testpar, "lower_priority"),
                   unittest.mock.patch.object(verify.worktree, "prepare", lambda *a: Path("snap")),
                   unittest.mock.patch.object(verify.worktree, "rev_parse", lambda r: "abcdef0123456789"),
                   unittest.mock.patch.object(verify, "np_check", lambda d: True),
                   unittest.mock.patch.object(verify, "export_check", lambda d, t: True),
                   unittest.mock.patch.object(verify, "run_clippy", lambda d, a, t, label: (seen["clippy"].append(label), True)[1]),
                   unittest.mock.patch.object(Path, "write_text"), unittest.mock.patch.object(Path, "mkdir")]
        for pt in patches:
            pt.start()
            self.addCleanup(pt.stop)
        self.assertEqual(verify.main(argv), 0)
        return seen

    def test_default_keeps_both_profiles_and_both_clippy_passes(self):
        seen = self.run_verify(["HEAD", "--perf-layer"])
        self.assertNotIn("--profile", seen["testpar"][0])
        self.assertEqual(seen["clippy"], ["clippy", "clippy perf-layer"])

    def test_release_only_drops_the_checked_profile_and_the_default_clippy(self):
        seen = self.run_verify(["HEAD", "--perf-layer", "--export", "--release-only"])
        first = seen["testpar"][0]
        self.assertEqual(first[first.index("--profile") + 1], "release")
        self.assertEqual(first.count("--profile"), 1)
        self.assertNotIn("--release-only", first)
        self.assertEqual(seen["clippy"], ["clippy perf-layer"])

    def test_release_only_without_perf_layer_still_lints_the_default_pass(self):
        seen = self.run_verify(["HEAD", "--release-only"])
        self.assertEqual(seen["clippy"], ["clippy"])

    def test_remote_verify_passes_the_flag_on(self):
        text = Path(pl.SCRIPTS, "remote.py").read_text(encoding="utf-8")
        self.assertIn('"--release-only"', text)


if __name__ == "__main__":
    unittest.main()
