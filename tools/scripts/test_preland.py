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
            self.assertEqual(pl.test_jobs({"test_crates": ["core", "plain"]}, td), [(True, ["core"]), (False, ["plain"])])
            self.assertEqual(pl.test_jobs({"test_crates": ["plain"]}, td), [(False, ["plain"])])
            self.assertEqual(pl.test_jobs({"test_crates": ["core"]}, td), [(True, ["core"])])
            self.assertEqual(pl.test_jobs({"test_crates": None}, td), [(True, None)])
            self.assertEqual(pl.test_jobs({"test_crates": []}, td), [])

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

    def test_remote_plan_puts_dry_run_before_the_separator(self):
        done = subprocess.CompletedProcess([], 0, "[remote] auto -> oracle (x)\n", "")
        with unittest.mock.patch.object(pl.subprocess, "run", return_value=done) as run:
            pl.remote_plan(["test", "--vm", "auto", "--no-goldens", "--", "--profile", "release", "-p", "x"])
        args = run.call_args.args[0]
        self.assertEqual(args[3:], ["test", "--vm", "auto", "--no-goldens", "--dry-run", "--", "--profile", "release", "-p", "x"])


if __name__ == "__main__":
    unittest.main()
