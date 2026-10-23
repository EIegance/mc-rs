#!/usr/bin/env python3
"""Unit tests for ench_sim.py (the ENCH balancing model). Fast: small samples only.

Run: python -I tools/scripts/test_ench_sim.py
"""
import random
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import ench_sim as s  # noqa: E402


class JavaRandomTest(unittest.TestCase):
    def test_known_values(self):
        self.assertEqual(s.JavaRandom(0).next(32), -1155484576)
        self.assertEqual(s.JavaRandom(0).next_float(), 0.7309677600860596)
        r = s.JavaRandom(42)
        self.assertTrue(all(0 <= r.next_int(7) < 7 for _ in range(1000)))


class TableTest(unittest.TestCase):
    def test_cost_table(self):
        got = [s.table_cost(L) for L in range(1, 31)]
        self.assertEqual(got, [1, 1, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 5, 5, 5, 6, 6, 6, 7, 7, 7, 8, 8, 8, 8, 9, 9, 9, 10, 10])
        self.assertEqual(s.table_cost(0), 1)
        self.assertEqual(s.table_cost(40), 10)

    def test_k1_is_vanilla_draw_for_draw(self):
        c = dict(s.DEFAULTS, bias_candidates=1)
        a, b = s.JavaRandom(7), s.JavaRandom(7)
        for _ in range(500):
            self.assertEqual(s.biased_entries(a, "diamond_pickaxe", 30, c), s.vanilla_entries(b, "diamond_pickaxe", 30))
        self.assertEqual(a.seed, b.seed)

    def test_vanilla_never_reaches_eff5_on_diamond(self):
        r = s.JavaRandom(1)
        for _ in range(3000):
            for e, lvl in s.vanilla_entries(r, "diamond_pickaxe", 30):
                self.assertFalse(e == 32 and lvl == 5)

    def test_bias_cuts_eff3_only(self):
        n = 20000
        cnt, _ = s.sample("diamond_pickaxe", 30, n, 164, True)
        self.assertLess(cnt[((32, 3),)] / n, 0.02)
        singles = sum(v for k, v in cnt.items() if len(k) == 1) / n
        self.assertTrue(0.05 < singles < 0.20, singles)

    def test_bonus_only_eligible_once(self):
        r = s.JavaRandom(3)
        for _ in range(20000):
            ents = s.vanilla_entries(r, "diamond_pickaxe", 30)
            out, b = s.bonus_roll(r, ents)
            raised = [(x, y) for x, y in zip(ents, out) if x != y]
            self.assertEqual(len(raised), 1 if b else 0)
            for (e, lvl), (_, new) in raised:
                self.assertIn(e, s.DEFAULTS["bonus_eligible"])
                self.assertEqual(lvl, s.MAX_LEVEL[e])
                self.assertEqual(new - lvl, b)


class RepairTest(unittest.TestCase):
    def test_first_bar_is_base_cost(self):
        self.assertEqual(s.quote(0, 1561, 1561, 4.0, 1.58), 4)
        self.assertEqual(s.quote(0, 1561, 1561, 2.0, 1.29), 2)

    def test_split_never_cheaper(self):
        rnd = random.Random(5)
        for _ in range(3000):
            D = rnd.choice([32, 250, 1561, 528])
            k, g = rnd.uniform(2, 8), rnd.uniform(1.05, 1.9)
            q0, total = rnd.randrange(0, 15 * s.MICRO), rnd.randrange(1, D + 1)
            single = s.quote(q0, total, D, k, g)
            cut = sorted(rnd.sample(range(1, total), min(3, total - 1))) if total > 1 else []
            q, split = q0, 0
            for p in [y - x for x, y in zip([0] + cut, cut + [total])]:
                split += s.quote(q, p, D, k, g)
                q += s.debt_delta(p, D)
            self.assertGreaterEqual(split, single)

    def test_price_monotone(self):
        last = -1
        for q in range(0, 40 * s.MICRO, 99_991):
            v = s.price(q, 6.4, 1.28)
            self.assertGreaterEqual(v, last)
            last = v

    def test_unaffordable(self):
        self.assertIsNone(s.quote(200 * s.MICRO, 1561, 1561, 4.0, 1.58))


if __name__ == "__main__":
    unittest.main()
