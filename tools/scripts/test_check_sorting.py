"""Unit tests of the pure helpers of check_sorting.py (EXT-SORT-4):  python -I tools/scripts/test_check_sorting.py"""
import json
import sys
import tempfile
import unittest
from collections import Counter
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_sorting as S  # noqa: E402


class Helpers(unittest.TestCase):
    def test_inventory_slots_of_a_container_window_and_of_window_zero(self):
        # a 27-slot chest: the main part follows the container, the hotbar the main part; window 0: hotbar 36-44, main 9-35
        self.assertEqual([S.inv_slot(27, i) for i in (0, 8, 9, 35)], [54, 62, 27, 53])
        self.assertEqual([S.inv_slot(0, i) for i in (0, 8, 9, 35)], [36, 44, 9, 35])
        self.assertEqual(S.inv_slot(5, 9), 5)

    def test_a_key_holds_its_modifiers_while_it_is_pressed(self):
        self.assertEqual(S.key(19), ["key:19", "wait:3", "unkey:19"])
        self.assertEqual(S.key(47, (29,)), ["hold:29", "key:47", "wait:3", "unkey:47", "release:29"])

    def test_the_scramble_swaps_three_clicks_a_swap_inside_the_range(self):
        import random
        steps = S.scramble(random.Random(1), 27, 4, 3, 9)
        self.assertEqual(len(steps), 12)
        for s in steps:
            slot = int(s.split(":")[1].split(",")[0])
            self.assertTrue(3 <= slot < 9, s)

    def test_a_tally_adds_up_the_player_from_the_armour_on_and_the_containers_own_slots(self):
        d = {"w0": {"1": "4*64@0", "5": "4*10@0", "9": "35*3@14"}, "open": {"0": "4*5@0", "26": "1*1@0", "27": "35*3@14", "30": "4*10@0"}}
        self.assertEqual(S.tally(d, 27), Counter({"4@0": 15, "35@14": 3, "1@0": 1}))
        self.assertEqual(S.tally_open(d, 27), Counter({"4@0": 5, "1@0": 1}))
        self.assertEqual(S.tally(d, 0), Counter({"4@0": 10, "35@14": 3}))

    def test_stacks_total_reads_two_and_three_part_stacks(self):
        self.assertEqual(S.stacks_total([(1, 64), (1, 3, 0), (35, 2, 14)]), Counter({"1@0": 67, "35@14": 2}))

    def test_the_last_target_of_a_segment_is_the_last_plan(self):
        text = "x\n[sort] target w7: 0=1*2@0 1=-\n[sort] done\n[sort] target w7: 0=-  1=4*9@0\n"
        self.assertEqual(S.last_target(text), (7, {"0": "-", "1": "4*9@0"}))
        self.assertIsNone(S.last_target("[sort] nothing to sort: x"))

    def test_a_segment_runs_from_the_end_of_one_dump_line_to_the_start_of_the_next(self):
        text = "a\n[client] dump one: w0={}\nmid\n[sort] x\n[client] dump two: w0={}\nz"
        self.assertEqual(S.seg(text, "one", "two"), "\nmid\n[sort] x\n")
        self.assertTrue(S.seg(text, None, "one").startswith("a"))

    def test_the_plan_counts_the_answer_wait_from_the_latency(self):
        class A:
            latency = 300
        self.assertEqual(S.Plan(A(), 27).wait, 8 + 6 + 4)


class Compare(unittest.TestCase):
    def run_compare(self, a, b):
        with tempfile.TemporaryDirectory() as d:
            pa, pb = Path(d) / "a.json", Path(d) / "b.json"
            pa.write_text(json.dumps(a))
            pb.write_text(json.dumps(b))
            return S.compare(str(pa), str(pb))

    def test_identical_runs_compare_clean_and_the_tower_is_left_out(self):
        s = {"chest": {"r": {"w0": {"9": "1*2@0"}, "open": {}, "cursor": "", "target": [1, {"0": "-"}]}}, "tower": {"final": {"w0": {}, "open": {"0": "1*1@0"}, "cursor": "", "target": None}}}
        t = json.loads(json.dumps(s))
        t["tower"]["final"]["open"]["0"] = "2*1@0"
        self.assertEqual(self.run_compare(s, t), 0)

    def test_a_difference_is_found(self):
        s = {"chest": {"r": {"w0": {}, "open": {"0": "1*2@0"}, "cursor": "", "target": None}}}
        t = json.loads(json.dumps(s))
        t["chest"]["r"]["open"]["0"] = "1*3@0"
        self.assertEqual(self.run_compare(s, t), 1)


if __name__ == "__main__":
    unittest.main()
