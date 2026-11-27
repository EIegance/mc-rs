"""Tests of the pure parts of soak_night.py: the schedule, the slope, the world integrity check, the tick-stat and phase-log readers, the summary."""
import gzip
import json
import struct
import sys
import tempfile
import unittest
import zlib
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import soak_night as sn  # noqa: E402


def region(chunks, comp=2):
    """A region file with `chunks` = {index: payload bytes} stored with the compression byte `comp`."""
    header = bytearray(8192)
    body = bytearray()
    sector = 2
    for i, payload in chunks.items():
        data = (zlib.compress(payload) if comp == 2 else payload)
        rec = struct.pack(">IB", len(data) + 1, comp) + data
        n = -(-len(rec) // 4096)
        header[4 * i:4 * i + 3] = sector.to_bytes(3, "big")
        header[4 * i + 3] = n
        body += rec + b"\x00" * (n * 4096 - len(rec))
        sector += n
    return bytes(header) + bytes(body)


def world(tmp, level=True):
    w = Path(tmp) / "world"
    (w / "region").mkdir(parents=True)
    (w / "players").mkdir()
    if level:
        (w / "level.dat").write_bytes(gzip.compress(b"\x0a\x00\x00\x0a\x00\x04Data\x00"))
    return w


class SoakNight(unittest.TestCase):
    def test_schedule_fills_three_slots_and_keeps_the_kinds(self):
        plan = sn.schedule(14.0)
        self.assertEqual({k for _, k, _ in plan}, set(sn.KINDS))
        load = [sum(m for s, _, m in plan if s == slot) for slot in range(3)]
        self.assertAlmostEqual(sum(load) / 60, 14.0 * 3, delta=0.5 * 3)
        self.assertLess(max(load) - min(load), 0.35 * 14 * 60)
        self.assertTrue(all(m >= 5 for _, _, m in plan))
        smoke = sn.schedule(1.0, smoke_minutes=4.0)
        self.assertTrue(all(m == 4.0 for _, _, m in smoke))

    def test_slope_per_hour(self):
        pts = [(t, 100 + t / 36.0) for t in range(0, 3600, 60)]  # 100 per hour
        self.assertAlmostEqual(sn.slope_per_hour(pts), 100.0, places=3)
        self.assertIsNone(sn.slope_per_hour(pts[:3]))
        self.assertIsNone(sn.slope_per_hour([(0, 1), (60, 1), (120, 1), (180, 1)]))  # under 5 minutes
        self.assertEqual(sn.slope_per_hour([(t, 5.0) for t in range(0, 1200, 100)]), 0.0)

    def test_percentiles(self):
        self.assertIsNone(sn.pct([], 50))
        self.assertEqual(sn.pct(list(range(1, 101)), 50), 51)
        self.assertEqual(sn.pct(list(range(1, 101)), 99), 100)

    def test_a_good_world_has_no_problems(self):
        with tempfile.TemporaryDirectory() as t:
            w = world(t)
            (w / "region" / "r.0.0.mca").write_bytes(region({0: b"abc" * 100, 61: b"x" * 10}))
            (w / "players" / "Bot1.dat").write_bytes(gzip.compress(b"\x0a"))
            probs, st = sn.check_world(w)
            self.assertEqual(probs, [])
            self.assertEqual(st, {"regions": 1, "chunks": 2})

    def test_zstd_framed_chunks_pass_and_other_compressions_do_not(self):
        with tempfile.TemporaryDirectory() as t:
            w = world(t)
            (w / "region" / "r.0.0.mca").write_bytes(region({0: b"\x28\xb5\x2f\xfd" + b"zz" * 10}, comp=4))
            self.assertEqual(sn.check_world(w)[0], [])
            (w / "region" / "r.0.0.mca").write_bytes(region({0: b"not zstd at all"}, comp=4))
            self.assertTrue(any("unknown compression" in p for p in sn.check_world(w)[0]))

    def test_damage_is_found(self):
        with tempfile.TemporaryDirectory() as t:
            w = world(t, level=False)
            reg = region({0: b"a" * 50, 61: b"b" * 50})
            (w / "region" / "r.0.0.mca").write_bytes(reg[:-4096] + b"\x00" * 100)  # a truncated tail: the file is not a multiple of 4096 and a chunk points outside
            (w / "players" / "Bot2.dat").write_bytes(b"garbage")
            probs, _ = sn.check_world(w)
            text = "\n".join(probs)
            self.assertIn("level.dat unreadable", text)
            self.assertIn("not a multiple of 4096", text)
            self.assertIn("points outside the file", text)
            self.assertIn("players/Bot2.dat", text)

    def test_an_empty_world_folder_does_not_crash(self):
        with tempfile.TemporaryDirectory() as t:
            probs, st = sn.check_world(Path(t) / "nothing")
            self.assertEqual(st["regions"], 0)
            self.assertTrue(probs)

    def test_tickstat_lines(self):
        text = ("[tickstat] 1200 ticks, mean 2.31 ms, p95 3.00 ms, p99 4.10 ms, max 9.99 ms; 12 players; memory 456789 kB\n"
                "noise\n[final] 5 ticks, mean 1.00 ms, p95 1.00 ms, p99 1.00 ms, max 1.00 ms; 0 players; memory 1 kB\n"
                "[tickstat] 1200 ticks, mean 3.00 ms, p95 3.00 ms, p99 5.00 ms, max 6.00 ms; 24 players; memory 500000 kB")
        self.assertEqual(sn.read_tickstat(text), [(2.31, 4.1, 9.99, 12, 456789), (3.0, 5.0, 6.0, 24, 500000)])

    def test_problem_and_lod_patterns(self):
        self.assertTrue(sn.PROBLEM.search("thread 'mesh-ahead-1' (28500) panicked at crates/mc-core/src/chunk.rs:276:33:"))
        self.assertFalse(sn.LOD_ERR.search("[lod] Some(IngestStats { live_chunks: 737, errors: 0, live_ns: 1 })"))
        self.assertTrue(sn.LOD_ERR.search("[lod] Some(IngestStats { errors: 3 })"))
        self.assertTrue(sn.LOD_ERR.search("[lod-strict] upload failed L1"))
        self.assertFalse(sn.LOD_ERR.search("[lod] view ViewStats { upload_failed: 0, mesh_gone: 0 }"))
        self.assertTrue(sn.LOD_ERR.search("[lod] view ViewStats { upload_failed: 2, mesh_gone: 0 }"))
        self.assertTrue(sn.LOD_ERR.search("[lod] the terrain cache x could not be opened: denied"))
        self.assertFalse(sn.LOD_ERR.search("[lod-cards] level 1 origin x 256 z 64 y 64 source Real: 450 card quads"))

    def test_phase_log_tail_counts_hitches_and_skips_a_half_line(self):
        with tempfile.TemporaryDirectory() as t:
            f = Path(t) / "phase.log"
            rows = ["1000.0 1 game 0 10 0 0 0 0.000 1 5 1.0 2.0 3.0", "1033.0 2 game 0 10 0 0 0 0.000 1 6 1.0 2.0 3.0", "1400.0 3 game -1 11 0 0 0 0.000 1 7 4.0 5.0 6.0",
                    "3000.0 4 game -1 11 0 0 0 0.000 1 8 4.0 5.0 6.0"]
            f.write_text("\n".join(rows) + "\n1")  # the last line is not finished
            tail = sn.PhaseTail(f)
            n, p50, p99, h = tail.poll()
            self.assertEqual(n, 3)
            self.assertEqual(h, {100: 2, 250: 2, 1000: 1})
            self.assertEqual(tail.last["dim"], -1)
            self.assertEqual(tail.last["z"], 6.0)
            self.assertEqual(sn.PhaseTail(Path(t) / "missing.log").poll(), None)

    def test_with_shots_inserts_shot_steps_without_breaking_the_end(self):
        steps = ["wait:40", "keys:f,100", "attack", "wait:100", "keys:fj,100", "leave"]
        out = sn.with_shots(steps, 400, Path("shots"), n=2)
        self.assertEqual(out[-1], "leave")
        self.assertEqual(sum(1 for s in out if s.startswith("shot:")), 2)

    def test_summary_lists_every_job_and_fails_on_a_failed_one(self):
        with tempfile.TemporaryDirectory() as t:
            good, bad = sn.Verdict("pc", "sp-defaults", 4), sn.Verdict("vm", "longhaul", 10)
            good.metrics = {"rss_slope_mb_h": 12.0, "p99_ms": 40.0, "hitch": {">250 ms": 1}}
            bad.fail("cycle 2: stop exited 101")
            rc = sn.summary(Path(t), [good, bad], "soak_night.py run")
            text = (Path(t) / "SUMMARY.md").read_text(encoding="utf-8")
            self.assertEqual(rc, 1)
            self.assertIn("| pc | sp-defaults | **PASS**", text)
            self.assertIn("| vm | longhaul | **FAIL**", text)
            self.assertIn("cycle 2: stop exited 101", text)
            again = sn.Verdict.from_json(json.loads(json.dumps(bad.to_json())))
            self.assertEqual((again.status, again.errors), ("FAIL", ["cycle 2: stop exited 101"]))


if __name__ == "__main__":
    unittest.main()
