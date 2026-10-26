"""Tests for perfbench.py's pure parts (the probe's output, perf script's samples, the summary and the table).

Run: python -I tools/scripts/test_perfbench.py
"""
import doctest
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import perfbench  # noqa: E402

PROBE = """\
TSC-free banner
clock CLOCK_THREAD_CPUTIME_ID (thread 2248896)
phase gen    cpu    1.000 s  wall    1.100 s  ticks     0  tick cpu ms: mean  0.000 median  0.000 p90  0.000 p95  0.000 p99  0.000 max  0.000
       625 chunks loaded, 1.600 ms cpu per chunk
phase crowd  cpu   12.500 s  wall   12.700 s  ticks   400  tick cpu ms: mean 31.250 median 28.000 p90 45.000 p95 52.000 p99 80.000 max 99.000
window crowd 1000000 13700000
       8 players at 1 blocks a tick; pending chunks at the end 3, loaded chunks 900
       pending block ticks 0, entities 812, chunks unloaded so far 0
phase busy   cpu   20.000 s  wall   21.000 s  ticks  1200  tick cpu ms: mean 16.700 median 15.000 p90 22.000 p95 25.500 p99 40.000 max 77.000
window busy 13800000 34800000
       entities at the end 2601, loaded chunks 900
       pending block ticks 5, entities 2601, chunks unloaded so far 0
"""


class ParseProbe(unittest.TestCase):
    def test_phases_thread_and_windows(self):
        r = perfbench.parse_probe(PROBE)
        self.assertEqual(r["thread"], "2248896")
        self.assertEqual(r["windows"], {"crowd": (1000000, 13700000), "busy": (13800000, 34800000)})
        busy = r["phases"]["busy"]
        self.assertEqual((busy["ticks"], busy["mean"], busy["median"], busy["p95"], busy["max"]), (1200, 16.7, 15.0, 25.5, 77.0))
        self.assertEqual(busy["cpu"], 20.0)
        self.assertEqual(busy["entities"], 2601)
        self.assertEqual(r["phases"]["crowd"]["entities"], 812)
        self.assertIsNone(r["phases"]["gen"]["entities"])
        self.assertNotIn("gen", r["windows"])

    def test_no_thread_line_is_none(self):
        r = perfbench.parse_probe("phase busy cpu 1.000 s wall 1.000 s ticks 1 tick cpu ms: mean 1.000 median 1.000 "
                                  "p90 1.000 p95 1.000 p99 1.000 max 1.000\n")
        self.assertIsNone(r["thread"])
        self.assertEqual(r["windows"], {})

    def test_the_windows_ignore_other_lines(self):
        self.assertEqual(perfbench.parse_probe("windowed text\nwindow busy 1 2 extra\n")["windows"], {})


class ParsePerfScript(unittest.TestCase):
    def test_samples_with_and_without_symbols(self):
        text = ("2248896 399068.487743494:            5a6953 PyUnicode_InternInPlace\n"
                "2248897 399068.488000000:  ffffffffb517559e [unknown]\n"
                "2248896 399068.489000001:  5a6953 core::ptr::drop_in_place<T> (inlined)\n"
                "perf: Woken up 1 times\n"
                "2248896 399068.490000000:  572515\n")
        self.assertEqual(perfbench.parse_perf_script(text), [
            (2248896, 399068487743494, "PyUnicode_InternInPlace"),
            (2248897, 399068488000000, "[unknown]"),
            (2248896, 399068489000001, "core::ptr::drop_in_place<T> (inlined)"),
            (2248896, 399068490000000, "[unknown]"),
        ])


class PerfSymbols(unittest.TestCase):
    def test_dso_names_for_the_unresolved_samples(self):
        text = ("2248896 399068.487743494:            5a6953 PyUnicode_InternInPlace (/x/perf_probe-A)\n"
                "2248897 399068.488000000:  ffffffffb517559e [unknown] ([kernel.kallsyms])\n"
                "2248896 399068.489000001:  5a6953 core::ptr::drop_in_place<T> (inlined) (/x/perf_probe-A)\n"
                "2248896 399068.490000000:  7f00 [unknown] (/usr/lib/x86_64-linux-gnu/libc.so.6)\n")
        self.assertEqual([s for _, _, s in perfbench.parse_perf_script(text)], [
            "PyUnicode_InternInPlace", "[kernel.kallsyms]", "core::ptr::drop_in_place<T> (inlined)", "[libc.so.6]"])


class Hotspots(unittest.TestCase):
    def test_only_the_tick_thread_inside_each_window(self):
        samples = [(7, 150, "tick"), (7, 160, "tick"), (7, 170, "tracker"), (8, 150, "worker"), (7, 250, "outside"),
                   (7, 100, "edge"), (7, 200, "edge_end")]
        h = perfbench.hotspots(samples, {"busy": (100, 200), "crowd": (300, 400)}, 7, top=2)
        self.assertEqual(h["busy"], {"samples": 5, "top": [["tick", 40.0], ["tracker", 20.0]]})
        self.assertEqual(h["crowd"], {"samples": 0, "top": []})


class Summary(unittest.TestCase):
    def test_medians_over_rounds_and_the_gain(self):
        def ph(mean, p95):
            return {"ticks": 10, "cpu": 1.0, "wall": 1.0, "mean": mean, "median": mean, "p90": p95, "p95": p95,
                    "p99": p95, "max": p95, "entities": 5}
        runs = {"A": {"busy": [ph(10.0, 20.0), ph(12.0, 30.0), ph(11.0, 25.0)]},
                "B": {"busy": [ph(8.0, 18.0), ph(9.0, 19.0), ph(8.5, 20.0)]}}
        s = perfbench.summarise(runs)
        self.assertEqual(s["A"]["busy"]["mean"], 11.0)
        self.assertEqual(s["A"]["busy"]["p95"], 25.0)
        self.assertEqual(s["A"]["busy"]["mean_range"], [10.0, 12.0])
        self.assertEqual(s["A"]["busy"]["rounds"], 3)
        self.assertEqual(s["B"]["busy"]["entities"], 5)
        self.assertAlmostEqual(perfbench.gain(s["A"]["busy"]["mean"], s["B"]["busy"]["mean"]), 100.0 * (11 - 8.5) / 11)
        self.assertIsNone(perfbench.gain(0.0, 1.0))

    def test_table_has_gain_and_hotspots(self):
        def st(mean):
            return {"rounds": 3, "ticks": 400, "entities": 2601, "mean": mean, "median": mean, "p95": mean * 2,
                    "cpu": 6.0, "mean_range": [mean, mean], "p90": 0, "p99": 0, "max": 0, "wall": 6.0}
        summary = {"A": {"busy": st(10.0)}, "B": {"busy": st(8.0)}}
        shares = {"A": {"busy": {"samples": 4, "top": [["tracker", 50.0]]}}}
        text = perfbench.table(summary, ["A", "B"], ["busy"], shares)
        self.assertIn("gain B over A, busy: mean +20.0 %", text)
        self.assertIn("hot A busy (4 samples): tracker 50.0", text)


class Scenes(unittest.TestCase):
    def test_survey_busy_keeps_fly_before_busy(self):
        # busy alone or before crowd has ~290 entities (perf-5 / sp15 notes); the survey's order has ~2900
        ph = perfbench.resolve_phases("survey-busy", None)
        self.assertEqual(ph, ["fly", "crowd", "busy", "tnt"])
        self.assertLess(ph.index("crowd"), ph.index("busy"))

    def test_scene_and_phases_exclusive(self):
        with self.assertRaises(SystemExit):
            perfbench.resolve_phases("survey-busy", ["busy"])


def load_tests(loader, tests, ignore):
    tests.addTests(doctest.DocTestSuite(perfbench))
    return tests


if __name__ == "__main__":
    unittest.main()
