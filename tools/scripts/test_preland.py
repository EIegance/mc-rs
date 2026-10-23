"""Unit tests of preland.py (the pure parts: changed files -> crates -> tests, the clippy passes it shares with verify.py,
the np check against a freshly generated table). No VM is touched: python -I tools/scripts/test_preland.py"""
import os
import subprocess
import sys
import tempfile
import unittest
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

    def plan(self, files, forced=()):
        return pl.plan(files, self.root, self.ws, self.scripts, forced)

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
        p = self.plan(["Cargo.lock"])
        self.assertTrue(p["all"])
        self.assertIsNone(p["test_crates"])
        self.assertEqual(pl.test_args(p, ["release"]), ["--profile", "release"])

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


if __name__ == "__main__":
    unittest.main()
