"""Tests for nightly.py (QUEUE HZW-5): the verify-output parsing, the compare with the previous night, the report text,
the disk skip, the previous-night lookup and the bisect's label/feature split. The build and the bisect probes need the VM
and are not run here."""
import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import nightly  # noqa: E402


def test(label, name, ok, secs):
    return {"label": label, "name": name, "ok": ok, "secs": secs}


class ParseVerify(unittest.TestCase):
    def test_ok_line(self):
        self.assertEqual(nightly.parse_verify_line("...\nVERIFY OK 1a2b3c4d in 3721s\n"), (True, "1a2b3c4d", 3721))

    def test_last_line_wins_and_failed(self):
        text = "VERIFY OK aaaaaaaa in 1s\n[verify] x\nVERIFY FAILED bbbbbbbb in 99s\n"
        self.assertEqual(nightly.parse_verify_line(text), (False, "bbbbbbbb", 99))

    def test_no_line(self):
        self.assertIsNone(nightly.parse_verify_line("Traceback ...\n"))

    def test_steps(self):
        text = ("[verify] np-triage check clean\n[verify] clippy clean\n[verify] clippy perf-layer FAILED\n"
                "[verify] export FAILED (mc_serve did not build)\n")
        self.assertEqual(nightly.parse_steps(text), {"np-triage": "ok", "clippy": "ok", "clippy-perf": "FAILED",
                                                     "export": "FAILED"})

    def test_steps_not_run_are_absent(self):
        self.assertEqual(nightly.parse_steps("[verify] np-triage check FAILED\n"), {"np-triage": "FAILED"})


class Labels(unittest.TestCase):
    def test_split_label(self):
        feats = ("mc-server/perf-layer", "client/vulkan")
        self.assertEqual(nightly.split_label("release", feats), ("release", []))
        self.assertEqual(nightly.split_label("release+perf-layer", feats), ("release", list(feats)))

    def test_collect_keeps_both_passes_apart(self):
        base = {"results": [{"profile": "release", "name": "a::t", "ok": True, "secs": 1.5}]}
        perf = {"results": [{"profile": "release", "name": "a::t", "ok": False, "secs": 2.0}]}
        tests = nightly.collect_tests(base, perf)
        self.assertEqual(set(tests), {"release | a::t", "release+perf-layer | a::t"})
        self.assertTrue(tests["release | a::t"]["ok"])
        self.assertFalse(tests["release+perf-layer | a::t"]["ok"])
        self.assertEqual(nightly.failures_of(tests), ["release+perf-layer | a::t"])

    def test_collect_without_perf_pass(self):
        self.assertEqual(len(nightly.collect_tests({"results": [{"profile": "release", "name": "x", "ok": True,
                                                                  "secs": 1}]}, None)), 1)
        self.assertEqual(nightly.collect_tests(None, None), {})


class Compare(unittest.TestCase):
    def night(self, tests, steps=None, date="2026-11-02", verdict="FAILED"):
        return {"date": date, "verdict": verdict, "tests": tests, "steps": steps or {}}

    def test_first_night_everything_failing_is_new(self):
        cur = self.night({"r | a": test("r", "a", False, 1.0), "r | b": test("r", "b", True, 2.0)})
        cmp = nightly.compare(None, cur)
        self.assertEqual(cmp["new_failures"], ["r | a"])
        self.assertIsNone(cmp["prev_date"])
        self.assertEqual(cmp["added"], 2)

    def test_new_still_and_newly_passing(self):
        prev = self.night({"r | a": test("r", "a", False, 1.0), "r | b": test("r", "b", True, 1.0),
                           "r | c": test("r", "c", False, 1.0), "r | gone": test("r", "gone", True, 1.0)})
        cur = self.night({"r | a": test("r", "a", True, 1.0), "r | b": test("r", "b", False, 1.0),
                          "r | c": test("r", "c", False, 1.0), "r | new": test("r", "new", False, 1.0)},
                         verdict="FAILED")
        cmp = nightly.compare(prev, cur)
        self.assertEqual(cmp["new_failures"], ["r | b", "r | new"])
        self.assertEqual(cmp["new_passes"], ["r | a"])
        self.assertEqual(cmp["still_failing"], 1)
        self.assertEqual((cmp["added"], cmp["removed"]), (1, 1))
        self.assertEqual(cmp["prev_date"], "2026-11-02")

    def test_duration_change_needs_ratio_and_seconds(self):
        prev = self.night({"r | slow": test("r", "slow", True, 100.0), "r | tiny": test("r", "tiny", True, 1.0),
                           "r | same": test("r", "same", True, 50.0)})
        cur = self.night({"r | slow": test("r", "slow", True, 180.0), "r | tiny": test("r", "tiny", True, 4.0),
                          "r | same": test("r", "same", True, 52.0)}, verdict="OK")
        cmp = nightly.compare(prev, cur)
        self.assertEqual(cmp["duration_changes"], [{"test": "r | slow", "prev_s": 100.0, "cur_s": 180.0}])
        self.assertEqual(cmp["duration_changes_total"], 1)

    def test_duration_list_is_capped_biggest_first(self):
        prev = self.night({f"r | t{i}": test("r", f"t{i}", True, 10.0) for i in range(15)})
        cur = self.night({f"r | t{i}": test("r", f"t{i}", True, 10.0 + 20 * i) for i in range(15)})
        cmp = nightly.compare(prev, cur, top=3)
        self.assertEqual(len(cmp["duration_changes"]), 3)
        self.assertEqual(cmp["duration_changes"][0]["test"], "r | t14")
        self.assertEqual(cmp["duration_changes_total"], 14)

    def test_step_failures(self):
        prev = self.night({}, steps={"clippy": "ok"})
        cur = self.night({}, steps={"clippy": "FAILED", "export": "ok", "np-triage": "FAILED"})
        self.assertEqual(nightly.compare(prev, cur)["new_step_failures"], ["clippy", "np-triage"])
        prev2 = self.night({}, steps={"clippy": "FAILED"})
        self.assertEqual(nightly.compare(prev2, cur)["new_step_failures"], ["np-triage"])

    def test_items_for_bisect(self):
        cmp = {"new_failures": ["release | pkg/t::x", "doctests (release) | doctests (release)"],
               "new_step_failures": ["clippy"]}
        self.assertEqual(nightly.new_items(cmp), [("release", "pkg/t::x"), ("doctests (release)", "doctests (release)"),
                                                  (nightly.STEP, "clippy")])


class Report(unittest.TestCase):
    def test_failed_night_text(self):
        cur = {"date": "2026-11-03", "verdict": "FAILED", "commit": "0123456789abcdef", "subject": "feat: x",
               "commit_time": "2026-11-02T18:00:00+00:00", "main_age_h": 15.2, "verify_line": "VERIFY FAILED 01234567 in 60s",
               "steps": {"clippy": "ok"}, "tests": {"release | a": test("release", "a", False, 1.0),
                                                    "release | b": test("release", "b", True, 1.0)},
               "failures": ["release | a"], "culprit": "(auto-bisect: first bad commit abc feat)",
               "free_gb_start": 380.0, "free_gb_end": 300.0, "warnings": ["stale"]}
        cur["compare"] = nightly.compare(None, cur)
        text = nightly.render_text(cur)
        self.assertTrue(text.startswith("NIGHTLY 2026-11-03: FAILED  commit 01234567 \"feat: x\""))
        self.assertIn("tests: 1 ok, 1 failed of 2", text)
        self.assertIn("NEW FAILURES:\n    - release | a", text)
        self.assertIn("CULPRIT: (auto-bisect: first bad commit abc feat)", text)
        self.assertIn("warning: stale", text)
        self.assertIn("vs previous night: none to compare with", text)

    def test_skipped_night_text(self):
        text = nightly.render_text({"date": "2026-11-03", "verdict": "SKIPPED", "reason": "only 50.0 GB free",
                                    "free_gb_start": 50.0})
        self.assertIn("NIGHTLY 2026-11-03: SKIPPED", text)
        self.assertIn("skipped: only 50.0 GB free", text)

    def test_ok_night_has_no_failure_section(self):
        cur = {"date": "2026-11-03", "verdict": "OK", "tests": {"release | a": test("release", "a", True, 1.0)},
               "steps": {}, "failures": []}
        cur["compare"] = nightly.compare(None, cur)
        self.assertNotIn("NEW FAILURES", nightly.render_text(cur))


class Skip(unittest.TestCase):
    def test_threshold(self):
        self.assertIsNotNone(nightly.skip_reason(99.9))
        self.assertIsNone(nightly.skip_reason(100.0))
        self.assertIsNone(nightly.skip_reason(381.0))
        self.assertIn("50.0 GB", nightly.skip_reason(50.0))


class PreviousNight(unittest.TestCase):
    def write(self, d, date, verdict):
        (Path(d) / f"{date}.json").write_text(json.dumps({"date": date, "verdict": verdict, "tests": {}}), encoding="utf-8")

    def test_skips_skipped_and_later_nights(self):
        with tempfile.TemporaryDirectory() as d:
            self.write(d, "2026-11-01", "OK")
            self.write(d, "2026-11-02", "SKIPPED")
            self.write(d, "2026-11-03", "FAILED")  # tonight's own file (a rerun) is not a previous night
            (Path(d) / "2026-11-02.txt").write_text("x", encoding="utf-8")
            (Path(d) / "junk.json").write_text("{", encoding="utf-8")
            self.assertEqual(nightly.latest_night(d, before="2026-11-03")["date"], "2026-11-01")
            self.assertEqual(nightly.latest_night(d, before="2026-11-02")["date"], "2026-11-01")
            self.assertEqual(nightly.latest_night(d)["date"], "2026-11-03")

    def test_missing_dir(self):
        with tempfile.TemporaryDirectory() as d:
            self.assertIsNone(nightly.latest_night(Path(d) / "nope"))

    def test_last_green_file_name_is_lands(self):
        self.assertEqual(nightly.LAST_GREEN, "last-green-full.txt")


class Plumbing(unittest.TestCase):
    def test_render_for_skip_has_no_commit(self):
        self.assertTrue(nightly.render_text({"date": "d", "verdict": "SKIPPED", "reason": "r"}).startswith("NIGHTLY d: SKIPPED"))

    def test_iso_is_utc(self):
        import datetime
        dt = datetime.datetime(2026, 11, 3, 9, 0, tzinfo=datetime.timezone.utc)
        self.assertEqual(nightly.iso(dt), "2026-11-03T09:00:00+00:00")


if __name__ == "__main__":
    unittest.main()
