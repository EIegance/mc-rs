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

    def test_unbreaking_any_is_only_with_the_option(self):
        ids_off = {e for e, _ in s.available(30, "diamond_sword")}
        ids_on = {e for e, _ in s.available(30, "diamond_sword", (34,))}
        self.assertNotIn(34, ids_off)
        self.assertIn(34, ids_on)
        self.assertEqual(ids_on - ids_off, {34})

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


def defaults_text():
    """The canonical text of ench_ext::config::EnchConfig::default() derived from ench_sim.DEFAULTS (keys sorted, floats via repr)."""
    D = s.DEFAULTS
    nm = {e: n.lower().replace(" ", "_") for e, n in s.NAMES.items()}
    o = {"table.cost.min": D["table_cost_min"], "table.cost.max": D["table_cost_max"], "table.cost.offer-cap": D["table_cost_offer_cap"]}
    for i, lapis in enumerate(D["lapis"]):
        o[f"table.lapis.{i + 1}"] = lapis
    o["table.books"] = "false"
    o["table.unbreaking-any"] = "true" if D["table_unbreaking_any"] else "false"
    o["table.vanilla-clients"] = "inventory-lapis"
    for e in s.NAMES:
        o[f"weight.{nm[e]}"] = s.WEIGHT[e]
        o[f"quality.value.{nm[e]}"] = repr(float(D["quality_value"][e]))
        o[f"power.weight.{nm[e]}"] = repr(float(D["power_weight"][e]))
    o["bias.candidates"] = D["bias_candidates"]
    o["bias.beta-max"] = repr(float(D["bias_beta_max"]))
    o["bias.start-level"] = D["bias_start_level"]
    o["bias.full-level"] = D["bias_full_level"]
    o["bias.exponent"] = D["bias_exponent"]
    o["quality.level-exponent"] = D["quality_level_exponent"]
    o["quality.extra-bonus"] = repr(float(D["quality_extra_bonus"]))
    o["bonus.plus1"] = D["bonus_plus1_per10000"]
    o["bonus.plus2"] = D["bonus_plus2_per10000"]
    o["bonus.eligible"] = ",".join(nm[e] for e in sorted(D["bonus_eligible"]))
    o["power.k"] = repr(float(D["power_k"]))
    for m, k in (("diamond", "diamond"), ("iron_ingot", "iron"), ("gold_ingot", "gold"), ("leather", "leather"), ("planks", "planks"), ("cobblestone", "cobblestone")):
        o[f"repair.m0.{m}"] = repr(float(D["m0"][k]))
    o["repair.x0"] = repr(float(D["x0"]))
    for a, b in (("repair.material.base-slope", "mat_base_mult_slope"), ("repair.material.growth-base", "mat_growth_base"),
                 ("repair.material.growth-slope", "mat_growth_slope"), ("repair.xp.base-slope", "xp_base_mult_slope"),
                 ("repair.xp.growth-base", "xp_growth_base"), ("repair.xp.growth-slope", "xp_growth_slope"), ("merge.debt", "merge_debt"),
                 ("merge.material-growth", "mat_merge_growth"), ("merge.material-growth-max", "mat_merge_growth_max"),
                 ("merge.xp-growth", "xp_merge_growth"), ("merge.xp-growth-max", "xp_merge_growth_max")):
        o[a] = repr(float(D[b]))
    for k in ("book-to-book", "book-to-item", "material-repair", "item-durability-repair", "item-enchant-merge"):
        o[f"policy.{k}"] = "true"
    o["anvil.rename-cost"] = str(D["anvil_rename_cost"])
    o["anvil.vanilla-chat-quotes"] = "true"
    o["display.lore-marker"] = "false"
    o["messages.hints"] = "false"
    return "".join(f"{k}={o[k]}\n" for k in sorted(o))


class ConfigGoldenTest(unittest.TestCase):
    def test_rust_defaults_golden_equals_the_sim_defaults(self):
        """crates/mc-core/tests/ench_config_defaults.properties (pinned by the Rust test `defaults_text_is_the_golden`) == ench_sim.DEFAULTS."""
        golden = Path(__file__).resolve().parents[2] / "crates" / "mc-core" / "tests" / "ench_config_defaults.properties"
        self.assertEqual(golden.read_text(encoding="utf-8").replace("\r\n", "\n"), defaults_text())


class QuoteGoldenTest(unittest.TestCase):
    def test_rust_quote_golden_equals_the_script(self):
        """crates/mc-core/tests/ench_quote_golden.txt (pinned by the Rust test `golden_quotes_equal_the_script`) == `ench_sim.py golden` quote lines."""
        import contextlib
        import io
        buf = io.StringIO()
        with contextlib.redirect_stdout(buf):
            s.cmd_golden(type("A", (), {"seed": 164})())
        want = "".join(line + "\n" for line in buf.getvalue().splitlines() if line.startswith("quote "))
        golden = Path(__file__).resolve().parents[2] / "crates" / "mc-core" / "tests" / "ench_quote_golden.txt"
        self.assertEqual(golden.read_text(encoding="utf-8").replace("\r\n", "\n"), want)


class TableGoldenTest(unittest.TestCase):
    def test_rust_table_golden_is_what_the_sim_prints(self):
        """crates/mc-core/tests/ench_golden.txt (replayed by crates/mc-core/tests/ench_table.rs) == `ench_sim.py golden` ench lines, seed 164."""
        import contextlib
        import io
        buf = io.StringIO()
        with contextlib.redirect_stdout(buf):
            s.cmd_golden(type("A", (), {"seed": 164})())
        want = [ln for ln in buf.getvalue().splitlines() if ln.startswith("ench ")]
        golden = Path(__file__).resolve().parents[2] / "crates" / "mc-core" / "tests" / "ench_golden.txt"
        self.assertEqual(golden.read_text(encoding="utf-8").splitlines(), want)


if __name__ == "__main__":
    unittest.main()
