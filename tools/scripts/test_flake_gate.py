"""Unit tests of flake_gate.py (the flake gate's pure parts: changed #[test] fns from two texts, the known-flaky list, the
testpar result lines, the gate's counts). No VM and no cargo: python -I tools/scripts/test_flake_gate.py"""
import re
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import flake_gate as fg  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]

SRC = """
pub fn helper() -> u32 { 1 }

#[test]
fn adds_up() {
    assert_eq!(helper(), 1);
}

#[cfg(test)]
mod more {
    #[test]
    fn nested_braces() {
        for i in 0..2 { if i > 0 { let _ = "x"; } }
    }
}
"""


class TestFns(unittest.TestCase):
    def test_finds_only_the_test_fns_with_their_bodies(self):
        fns = fg.test_fns(SRC)
        self.assertEqual(sorted(fns), ["adds_up", "nested_braces"])
        self.assertIn("assert_eq!(helper(), 1);", fns["adds_up"])
        self.assertTrue(fns["nested_braces"].endswith("}"))
        self.assertNotIn("helper", fns["nested_braces"])

    def test_a_fn_with_generics_and_a_result_return_is_a_test(self):
        fns = fg.test_fns("#[test]\nfn gen<T: Clone>() -> Result<(), String> { Ok(()) }\n")
        self.assertEqual(list(fns), ["gen"])

    def test_empty_and_none_texts(self):
        self.assertEqual(fg.test_fns(""), {})
        self.assertEqual(fg.test_fns(None), {})


class ChangedNames(unittest.TestCase):
    def test_a_new_file_has_every_test_changed(self):
        self.assertEqual(fg.changed_names(SRC, None), ["adds_up", "nested_braces"])

    def test_an_unchanged_text_has_none(self):
        self.assertEqual(fg.changed_names(SRC, SRC), [])

    def test_a_changed_body_is_found_and_only_that_one(self):
        now = SRC.replace("assert_eq!(helper(), 1);", "assert_eq!(helper(), 2);")
        self.assertEqual(fg.changed_names(now, SRC), ["adds_up"])

    def test_a_re_indent_or_a_blank_line_is_not_a_change(self):
        now = SRC.replace("    assert_eq!(helper(), 1);", "\t\tassert_eq!(helper(),   1);\n")
        self.assertEqual(fg.changed_names(now, SRC), [])

    def test_a_new_test_and_a_renamed_one_are_changed(self):
        now = SRC + "\n#[test]\nfn brand_new() { }\n"
        self.assertEqual(fg.changed_names(now, SRC), ["brand_new"])
        renamed = SRC.replace("fn adds_up", "fn adds_together")
        self.assertEqual(fg.changed_names(renamed, SRC), ["adds_together"])

    def test_a_removed_test_is_not_listed(self):
        self.assertEqual(fg.changed_names("pub fn x() {}\n", SRC), [])


class LoadFlaky(unittest.TestCase):
    def test_entries_comments_and_blank_lines(self):
        text = ("# header comment\n\nmc-core/wg::a_cave  # timing, 2026-10-31\n"
                "  mc-server/socket_forward::the_ping  #   port clash, 2026-10-31  \n")
        got = fg.load_flaky(text)
        self.assertEqual([(e["crate"], e["test"], e["line"]) for e in got],
                         [("mc-core", "wg::a_cave", 3), ("mc-server", "socket_forward::the_ping", 4)])
        self.assertEqual(got[1]["reason"], "port clash, 2026-10-31")

    def test_a_line_without_a_reason_is_rejected_with_its_number(self):
        for bad in ("mc-core/wg::a_cave\n", "mc-core/wg::a_cave  #\n", "mc-core/wg::a_cave #   \n"):
            with self.assertRaises(ValueError) as cm:
                fg.load_flaky("# ok\n" + bad)
            self.assertIn("line 2", str(cm.exception))
            self.assertIn("reason", str(cm.exception))

    def test_a_name_without_a_crate_is_rejected(self):
        for bad in ("a_cave  # reason\n", "/a_cave  # reason\n", "mc-core/  # reason\n", "mc-core/two names  # r\n"):
            with self.assertRaises(ValueError):
                fg.load_flaky(bad)

    def test_an_empty_file_has_no_entries(self):
        self.assertEqual(fg.load_flaky(""), [])
        self.assertEqual(fg.load_flaky_file(Path(tempfile_dir())), [])


def tempfile_dir():
    import tempfile
    return tempfile.mkdtemp(prefix="flake-gate-test-")


class FlakyMatch(unittest.TestCase):
    ENTRIES = fg.load_flaky("mc-core/wg_t2_graph::a_cave  # r1\nmc-server/mesh::deep::probe  # r2\n"
                            "client/mesh_bench  # r3\nmc-core/solo_name  # r4\n")

    def test_full_binary_and_test_name(self):
        self.assertEqual(fg.flaky_reason(self.ENTRIES, "mc-core/wg_t2_graph::a_cave"), "r1")

    def test_module_path_below_the_binary(self):
        self.assertEqual(fg.flaky_reason(self.ENTRIES, "mc-server/mc-server::mesh::deep::probe"), "r2")

    def test_bare_name_matches_any_binary_of_the_crate(self):
        self.assertEqual(fg.flaky_reason(self.ENTRIES, "client/mc-client::mesh_bench"), "r3")
        self.assertEqual(fg.flaky_reason(self.ENTRIES, "mc-core/anything::solo_name"), "r4")

    def test_other_crates_and_other_tests_do_not_match(self):
        self.assertIsNone(fg.flaky_reason(self.ENTRIES, "mc-server/wg_t2_graph::a_cave"))
        self.assertIsNone(fg.flaky_reason(self.ENTRIES, "mc-core/wg_t2_graph::a_cave_graph"))
        self.assertIsNone(fg.flaky_reason(self.ENTRIES, "mc-core/wg_t2_graph::other"))
        self.assertIsNone(fg.flaky_reason(self.ENTRIES, "client/mc-client::mesh_bench_more"))


class RunLines(unittest.TestCase):
    LOG = (
        "[testpar] 6 jobs on 4 workers\n"
        "[testpar] ok              12.3s    456MB  release  mc-core/wg_t2_graph::a_cave#1\n"
        "[testpar] FAIL              0.4s     12MB  release  mc-core/wg_t2_graph::a_cave#2\n"
        "[testpar] FAIL (timeout)  600.0s    99MB  release  client/mc-client::mesh_bench#0\n"
        "[testpar] ok               1.0s     3MB  release  mc-core/other::x\n"
        "[testpar] 2 passed, 1 failed; build 3s, tests 4s wall / 5s summed; report x\n"
        "\n=== FAILED release mc-core/wg_t2_graph::a_cave#2 (U:/mcwt/a.log)\n"
        "=== FAILED release client/mc-client::mesh_bench (U:/mcwt/b.log)\n"
        "=== FAILED release doctests (release) (U:/mcwt/c.log)\n"
    )

    def test_result_lines_with_repeat_suffixes_and_timeouts(self):
        self.assertEqual(fg.run_results(self.LOG), [
            ("mc-core/wg_t2_graph::a_cave", True), ("mc-core/wg_t2_graph::a_cave", False),
            ("client/mc-client::mesh_bench", False), ("mc-core/other::x", True)])

    def test_failed_headers(self):
        self.assertEqual(fg.failed_names(self.LOG), [
            "mc-core/wg_t2_graph::a_cave#2", "client/mc-client::mesh_bench", "doctests (release)"])

    def test_empty_log(self):
        self.assertEqual(fg.run_results(""), [])
        self.assertEqual(fg.failed_names(None), [])


class GateCounts(unittest.TestCase):
    CHANGED = [("mc-core", "adds_up"), ("mc-core", "new_one")]

    def test_counts_per_test_for_the_changed_ones_only(self):
        results = [("mc-core/a::adds_up", True), ("mc-core/a::adds_up", True), ("mc-core/a::adds_up", True),
                   ("mc-core/b::adds_up", False), ("mc-core/b::unrelated", True),
                   ("mc-core/a::new_one", True), ("mc-core/a::new_one", False), ("mc-core/a::new_one", True)]
        counts = fg.gate_counts(results, self.CHANGED)
        self.assertEqual(counts, {"mc-core/a::adds_up": (3, 3), "mc-core/b::adds_up": (0, 1),
                                  "mc-core/a::new_one": (2, 3)})
        bad, short, not_run = fg.gate_problems(counts, self.CHANGED)
        self.assertEqual(bad, {"mc-core/b::adds_up": (0, 1), "mc-core/a::new_one": (2, 3)})
        self.assertEqual(short, {})
        self.assertEqual(not_run, [])

    def test_a_short_run_and_a_test_that_did_not_run_are_reported(self):
        counts = fg.gate_counts([("mc-core/a::adds_up", True), ("mc-core/a::adds_up", True)], self.CHANGED)
        bad, short, not_run = fg.gate_problems(counts, self.CHANGED)
        self.assertEqual(bad, {})
        self.assertEqual(short, {"mc-core/a::adds_up": (2, 2)})
        self.assertEqual(not_run, [("mc-core", "new_one")])


class SeedList(unittest.TestCase):
    """tools/flaky_tests.txt parses, and every listed test is a real #[test] fn of its crate (a typo would never match)."""

    def test_the_repo_list_parses_and_names_real_tests(self):
        entries = fg.load_flaky_file(ROOT)
        self.assertGreaterEqual(len(entries), 6)
        for e in entries:
            fn = e["test"].rsplit("::", 1)[-1]
            text = "\n".join(p.read_text(encoding="utf-8", errors="replace")
                             for p in Path(ROOT, "crates", e["crate"]).rglob("*.rs"))
            self.assertRegex(text, r"fn\s+" + re.escape(fn) + r"\s*\(", f"no test fn {fn} in crates/{e['crate']}")
            self.assertTrue(e["reason"], e)


if __name__ == "__main__":
    unittest.main()
