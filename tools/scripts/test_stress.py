"""Tests for stress.py's pure parts (frame-log statistics, scenario table, report parsing, history, baseline, comparison table).

Run: python -I tools/scripts/test_stress.py
"""
import doctest
import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import stress  # noqa: E402


def frames(n, wall=10.0, bt0=0, **cols):
    return [(wall, {"#bt": bt0 + i, **{k: v for k, v in cols.items()}}) for i in range(n)]


class FrameStats(unittest.TestCase):
    def test_window_and_means(self):
        rows = frames(100, wall=8.0, cpu_total=2.0, **{"#rt_terrain_us": 500.0, "#rt_frame_us": 3000.0, "#rt_fence_us": 2000.0, "#rt_acquire_us": 100.0, "#rt_present_us": 200.0,
                                                       "#gpu_us": 4000.0, "#gp_lod": 1500.0, "#rt_lod_us": 80.0})
        st = stress.frame_stats(rows, 10, 59)
        self.assertEqual(st["frames"], 50)
        self.assertAlmostEqual(st["fps"], 125.0)
        self.assertAlmostEqual(st["main_ms"], 2.0)
        self.assertAlmostEqual(st["rt_frame"], 3.0)
        self.assertAlmostEqual(st["rt_work"], 1.2)  # 3500 busy - 2300 of blocking calls
        self.assertAlmostEqual(st["rt_fence"], 2.0)
        self.assertAlmostEqual(st["rt_swap"], 0.3)
        self.assertAlmostEqual(st["lod_gpu"], 1.5)
        self.assertAlmostEqual(st["lod_cpu"], 0.08)
        self.assertAlmostEqual(st["gpu_ms"], 4.0)

    def test_too_few_frames_is_none(self):
        self.assertIsNone(stress.frame_stats(frames(20), 0, 100))
        self.assertIsNone(stress.frame_stats([], 0, 100))

    def test_one_percent_low(self):
        rows = frames(200, wall=10.0)
        rows[5] = (100.0, rows[5][1])
        rows[6] = (50.0, rows[6][1])
        st = stress.frame_stats(rows, 0, 1000)
        self.assertAlmostEqual(st["low1"], 1000.0 / 75.0)  # the slowest 2 of 200
        self.assertEqual(stress.low1_fps([]), 0.0)

    def test_median_of_rounds(self):
        m = stress.median_runs([{"fps": 90.0, "frames": 5}, None, {"fps": 110.0, "frames": 7}, {"fps": 100.0, "frames": 6}])
        self.assertEqual((m["fps"], m["rounds"]), (100.0, 3))
        self.assertIsNone(stress.median_runs([None]))


class Scenarios(unittest.TestCase):
    def test_every_client_scenario_is_complete(self):
        meta = {"spawn": [100, 70, 200], "cube": [108, 71, 200]}
        for name, sc in stress.CLIENT.items():
            w0, w1 = stress.window(sc["path"])
            self.assertGreater(w1, w0, name)
            self.assertIn(sc["world"], ("bench", "world80", *stress.WORLDS), name)
            cam = sc["cam"](meta)
            self.assertEqual(set(cam), {"x", "y", "z", "yaw", "pitch"}, name)
            text = stress.spec_text(cam, sc["path"])
            for key in ("x", "y", "z", "warm", "spin", "fly", "tail", "speed", "flyyaw", "back"):
                self.assertIn(f"\n{key}=", "\n" + text, f"{name} {key}")

    def test_the_server_scenarios_name_known_groups_and_phases(self):
        for name, sc in stress.SERVER.items():
            self.assertIn(sc["phase"], stress.SERVER_GROUPS[sc["group"]]["phases"], name)

    def test_the_eight_standard_scenarios_exist(self):
        self.assertEqual(len(stress.CLIENT) >= 6 and len(stress.SERVER) >= 2, True)

    def test_pick(self):
        self.assertEqual(stress.pick(stress.CLIENT, "tnt,flyover32"), ["flyover32", "tnt"])
        self.assertEqual(stress.pick(stress.CLIENT, None), list(stress.CLIENT))
        with self.assertRaises(SystemExit):
            stress.pick(stress.CLIENT, "nope")

    def test_native_rd_80_is_skipped_below_the_clients_reach(self):
        self.assertFalse(stress.runnable("native80", 32))
        self.assertTrue(stress.runnable("native80", 80))
        self.assertTrue(stress.runnable("flyover32", 32))
        self.assertEqual(stress.rd_max('x slider("render_distance", Video, "Render Dist.", 2, 80, 1, "", "", Live)'), 80)
        self.assertEqual(stress.rd_max("nothing"), 0)

    def test_the_current_registry_is_readable(self):
        text = (Path(__file__).resolve().parents[2] / "crates/mc-settings/src/registry.rs").read_text(encoding="utf-8")
        self.assertGreaterEqual(stress.rd_max(text), 32)


class ServerParsing(unittest.TestCase):
    def test_report_rows(self):
        rep = {"summary": {"A": {"busy": {"wall": 24.0, "ticks": 1200, "mean": 15.0, "p99": 30.0, "imean": 9.5, "entities": 2900}},
                           "B": {"busy": {"wall": 12.0, "ticks": 1200, "mean": 7.0, "p99": 14.0, "entities": 2900}}}}
        out = stress.parse_report(rep, ("A", "B"))
        self.assertAlmostEqual(out["A"]["busy"]["wall_ms"], 20.0)
        self.assertEqual(out["A"]["busy"]["minsn"], 9.5)
        self.assertNotIn("minsn", out["B"]["busy"])  # no counters: no instruction number

    def test_probe_meta(self):
        log = "clock x\nspawn 161 70 -264\nphase tntbuild ...\n  cube at 169 71 -264, 729 primed with fuse 500\n"
        self.assertEqual(stress.parse_probe_meta(log), {"spawn": [161, 70, -264], "cube": [169, 71, -264]})
        self.assertEqual(stress.parse_probe_meta("nothing"), {})


class Tables(unittest.TestCase):
    RES = {"flyover32": {"fps": 100.0, "low1": 60.0, "main_ms": 4.0, "rt_work": 3.0, "rt_fence": 1.0, "rt_swap": 0.5, "gpu_ms": 5.0, "lod_gpu": 2.0, "lod_cpu": 0.1}}

    def test_deltas_are_positive_when_better(self):
        self.assertAlmostEqual(stress.delta_pct(100.0, 110.0, True), 10.0)
        self.assertAlmostEqual(stress.delta_pct(10.0, 8.0, False), 20.0)
        self.assertIsNone(stress.delta_pct(0, 5, True))

    def test_compare_table(self):
        base = {"flyover32": {"fps": 50.0, "low1": 60.0, "main_ms": 8.0, "rt_work": 3.0, "gpu_ms": 5.0}}
        t = stress.compare_table("client", self.RES, base, "baseline abc")
        self.assertIn("flyover32", t)
        self.assertIn("100.0 (+100%)", t)
        self.assertIn("4.00 (+50%)", t)
        self.assertIn("(percent: positive = better than baseline abc)", t)
        self.assertNotIn("%)", stress.compare_table("client", self.RES, None))

    def test_missing_scenario_is_a_dash(self):
        self.assertIn("-", stress.compare_table("server", {"srv-farm": {"wall_ms": 1.0}}, None).splitlines()[2])

    def test_history_rows_append_in_their_own_table(self):
        row = stress.history_row("client", "2026-11-13", "abc", "pc / gpu", "baseline x2", self.RES)
        self.assertIn("| 100/60/4.0/3.0/1.0/0.5/5.0/2.0/0.10 |", row)
        text = stress.append_history("", "client", row)
        srow = stress.history_row("server", "2026-11-13", "abc", "oracle", "", {"srv-farm": {"wall_ms": 3.0, "cpu_ms": 2.5, "minsn": 7.25}})
        text = stress.append_history(text, "server", srow)
        row2 = stress.history_row("client", "2026-11-14", "def", "pc / gpu", "", self.RES)
        text = stress.append_history(text, "client", row2)
        lines = text.splitlines()
        i, j = lines.index("## Client"), lines.index("## Server")
        self.assertLess(i, j)
        self.assertEqual([l for l in lines[i:j] if l.startswith("| 2026")], [row, row2])  # in order, inside the client table
        self.assertEqual([l for l in lines[j:] if l.startswith("| 2026")], [srow])
        self.assertTrue(text.endswith("\n"))
        # the header row and its separator have as many cells as a data row
        hdr = next(l for l in lines[i:j] if l.startswith("| date"))
        self.assertEqual(hdr.count("|"), row.count("|"))

    def test_baseline_roundtrip(self):
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / "sub" / "b.json"
            self.assertEqual(stress.load_baseline(p), {})
            stress.store_baseline("client", "abc", "pc", self.RES, p)
            stress.store_baseline("server", "abc", "vm", {"srv-farm": {"wall_ms": 1.0}}, p)
            b = json.loads(p.read_text(encoding="utf-8"))
            self.assertEqual(b["client"]["scenarios"], self.RES)
            self.assertIn("srv-farm", b["server"]["scenarios"])
            stress.store_baseline("client", "def", "pc", {"tnt": {"fps": 1.0}}, p, merge=True)  # a subset run replaces only its scenarios
            c = json.loads(p.read_text(encoding="utf-8"))["client"]
            self.assertEqual(set(c["scenarios"]), {"flyover32", "tnt"})
            self.assertEqual(c["commit"], "def")


class NetIo(unittest.TestCase):
    LOG = (
        "noise\n"
        "BENCHROW clients=8 round=0 mode=inline user=4000000000 kernel=400000000 worst_us=50000 p99_us=40000 logged_in=8 chats=3\n"
        "BENCHROW clients=8 round=0 mode=threaded user=3900000000 kernel=300000000 worst_us=40000 p99_us=38000 logged_in=8 chats=3\n"
        "BENCHROW clients=8 round=1 mode=inline user=4200000000 kernel=420000000 worst_us=54000 p99_us=44000 logged_in=8 chats=3\n"
        "BENCHROW clients=8 round=1 mode=threaded user=4100000000 kernel=330000000 worst_us=42000 p99_us=40000 logged_in=8 chats=3\n"
    )

    def test_rows_means_and_table(self):
        rows = stress.parse_netio(self.LOG)
        self.assertEqual(len(rows), 4)
        m = stress.netio_means(rows)
        self.assertAlmostEqual(m[8]["inline"]["user_g"], 4.1)
        self.assertAlmostEqual(m[8]["threaded"]["worst_ms"], 41.0)
        table = stress.netio_table(m).splitlines()
        self.assertEqual(len(table), 4)
        self.assertIn("| 8 | threaded | 4.000 (-2.4 %)", table[3])

    def test_history_block_is_appended_once_with_its_heading(self):
        t = stress.append_netio_history("", "2026-11-14", "abc", "oracle VM", "x2", "| t |")
        t = stress.append_netio_history(t, "2026-11-15", "def", "oracle VM", "", "| u |")
        self.assertEqual(t.count("## Net I/O"), 1)
        self.assertIn("### 2026-11-15 def (oracle VM)", t)


class Doctests(unittest.TestCase):
    def test_doctests(self):
        self.assertEqual(doctest.testmod(stress).failed, 0)


if __name__ == "__main__":
    unittest.main()
