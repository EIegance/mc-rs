"""Balancing simulations for the enchanting / anvil / repair extension (ENCH, docs/extensions/enchanting-rework-design.md).

Pure Python, no dependencies; run with `python -I tools/scripts/ench_sim.py <section> [-n N] [--seed S]`.

Sections: costs, dist, tune, bonus, power, repair, split, overflow, golden, all.

The vanilla part is an exact port of 1.6.4's `EnchantmentHelper.getEnchantmentEntries` as the Rust core has it
(`crates/mc-core/src/enchant.rs`, oracle-tested): `java.util.Random` (48-bit LCG), the `float` noise in f32,
`getAvailableEnchantmentEntries` iterated in Java 8 `HashMap<Integer, _>` order (bucket = id & (cap - 1), then id),
`WeightedPicker.pick` over that order, the extra-pick loop `while nextInt(50) <= v; v >>= 1` that drops the
incompatible entries first. The extension part (quality bias, above-vanilla roll, power score, repair quote) is the
reference model the Rust implementation (ENCH slices) must reproduce; every default lives in DEFAULTS below.
"""

import argparse
import math
import random as pyrandom
import struct
import sys
from collections import Counter

# --------------------------------------------------------------------------------------------------------------------
# java.util.Random and f32


class JavaRandom:
    MULT = 0x5DEECE66D
    MASK = (1 << 48) - 1

    def __init__(self, seed):
        self.seed = (seed ^ self.MULT) & self.MASK

    def next(self, bits):
        self.seed = (self.seed * self.MULT + 0xB) & self.MASK
        r = self.seed >> (48 - bits)
        if r & (1 << (bits - 1)) and bits == 32:
            r -= 1 << 32
        return r

    def next_int(self, n):
        if n <= 0:
            raise ValueError("IllegalArgumentException")
        if n & -n == n:
            return (n * self.next(31)) >> 31
        while True:
            bits = self.next(31)
            val = bits % n
            if bits - val + (n - 1) < (1 << 31):
                return val

    def next_float(self):
        return self.next(24) / float(1 << 24)


def f32(x):
    return struct.unpack("<f", struct.pack("<f", x))[0]


F015 = f32(0.15)

# --------------------------------------------------------------------------------------------------------------------
# 1.6.4 enchantments (Enchantment.java + subclasses)

NAMES = {
    0: "Protection", 1: "Fire Protection", 2: "Feather Falling", 3: "Blast Protection", 4: "Projectile Protection",
    5: "Respiration", 6: "Aqua Affinity", 7: "Thorns", 16: "Sharpness", 17: "Smite", 18: "Bane of Arthropods",
    19: "Knockback", 20: "Fire Aspect", 21: "Looting", 32: "Efficiency", 33: "Silk Touch", 34: "Unbreaking",
    35: "Fortune", 48: "Power", 49: "Punch", 50: "Flame", 51: "Infinity",
}
SHORT = {
    0: "Prot", 1: "FireP", 2: "Feath", 3: "Blast", 4: "ProjP", 5: "Resp", 6: "Aqua", 7: "Thorn", 16: "Sharp",
    17: "Smite", 18: "Bane", 19: "Knock", 20: "FireA", 21: "Loot", 32: "Eff", 33: "Silk", 34: "Unb", 35: "Fort",
    48: "Pow", 49: "Punch", 50: "Flame", 51: "Inf",
}
WEIGHT = {0: 10, 1: 5, 2: 5, 3: 2, 4: 5, 5: 2, 6: 2, 7: 1, 16: 10, 17: 5, 18: 5, 19: 5, 20: 2, 21: 2, 32: 10, 33: 1,
          34: 5, 35: 2, 48: 10, 49: 2, 50: 2, 51: 1}
MAX_LEVEL = {0: 4, 1: 4, 2: 4, 3: 4, 4: 4, 5: 3, 6: 1, 7: 3, 16: 5, 17: 5, 18: 5, 19: 2, 20: 2, 21: 3, 32: 5, 33: 1,
             34: 3, 35: 3, 48: 5, 49: 2, 50: 1, 51: 1}
CATEGORY = {0: "armor", 1: "armor", 2: "feet", 3: "armor", 4: "armor", 5: "head", 6: "head", 7: "torso",
            16: "weapon", 17: "weapon", 18: "weapon", 19: "weapon", 20: "weapon", 21: "weapon",
            32: "digger", 33: "digger", 34: "digger", 35: "digger", 48: "bow", 49: "bow", 50: "bow", 51: "bow"}
ROMAN = ["0", "I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX", "X"]


def min_xp(e, lvl):
    if e <= 4:
        return [1, 10, 5, 5, 3][e] + (lvl - 1) * [11, 8, 6, 8, 6][e]
    return {
        5: 10 * lvl, 6: 1, 7: 10 + 20 * (lvl - 1),
        16: 1 + (lvl - 1) * 11, 17: 5 + (lvl - 1) * 8, 18: 5 + (lvl - 1) * 8,
        19: 5 + 20 * (lvl - 1), 20: 10 + 20 * (lvl - 1), 21: 15 + (lvl - 1) * 9,
        32: 1 + 10 * (lvl - 1), 33: 15, 34: 5 + (lvl - 1) * 8, 35: 15 + (lvl - 1) * 9,
        48: 1 + (lvl - 1) * 10, 49: 12 + (lvl - 1) * 20, 50: 20, 51: 20,
    }[e]


def max_xp(e, lvl):
    base = 1 + lvl * 10  # super.getMinXpRequirement(level)
    if e <= 4:
        return min_xp(e, lvl) + [20, 12, 10, 12, 15][e]
    if e == 5:
        return min_xp(e, lvl) + 30
    if e == 6:
        return min_xp(e, lvl) + 40
    if e in (7, 19, 20, 21, 32, 33, 34, 35):
        return base + 50
    if e in (16, 17, 18):
        return min_xp(e, lvl) + 20
    if e == 48:
        return min_xp(e, lvl) + 15
    if e == 49:
        return min_xp(e, lvl) + 25
    return 50  # flame, infinity


def compatible(a, b):
    """`a.isCompatible(b)` (receiver a)."""
    if a <= 4:
        if b <= 4:
            return a != b and (a == 2 or b == 2)
        return a != b
    if 16 <= a <= 18:
        return not (16 <= b <= 18)
    if a == 21:
        return a != b and b != 33
    if a == 33:
        return a != b and b != 35
    if a == 35:
        return a != b and b != 33
    return a != b


# items: name -> (enchantability, class, max damage, repair material, material name)
ITEMS = {
    "diamond_pickaxe": (10, "tool", 1561, "diamond"),
    "iron_pickaxe": (14, "tool", 250, "iron"),
    "gold_pickaxe": (22, "tool", 32, "gold"),
    "diamond_sword": (10, "sword", 1561, "diamond"),
    "iron_sword": (14, "sword", 250, "iron"),
    "diamond_chestplate": (10, "armor1", 33 * 16, "diamond"),
    "diamond_helmet": (10, "armor0", 33 * 11, "diamond"),
    "diamond_boots": (10, "armor3", 33 * 13, "diamond"),
    "iron_chestplate": (9, "armor1", 15 * 16, "iron"),
    "bow": (1, "bow", 384, "none"),
}


def can_enchant(cat, cls):
    if cls.startswith("armor"):
        slot = int(cls[-1])
        return cat == "armor" or (cat, slot) in (("head", 0), ("torso", 1), ("legs", 2), ("feet", 3))
    return (cls, cat) in (("sword", "weapon"), ("tool", "digger"), ("bow", "bow"))


_AVAIL = {}


def available(xp, item, extra=()):
    """`getAvailableEnchantmentEntries` as a Java 8 HashMap iterates it: [(id, level)]. `extra`: ids any damageable
    class may also get (the rework's table.unbreaking-any); vanilla passes none."""
    key = (xp, item, tuple(extra))
    if key in _AVAIL:
        return _AVAIL[key]
    cls = ITEMS[item][1]
    found = {}
    for e in sorted(NAMES):
        if can_enchant(CATEGORY[e], cls) or (cls != "other" and e in extra):
            for lvl in range(1, MAX_LEVEL[e] + 1):
                if min_xp(e, lvl) <= xp <= max_xp(e, lvl):
                    found[e] = lvl
    cap = 16
    while len(found) > cap * 3 // 4:
        cap *= 2
    out = sorted(found.items(), key=lambda kv: (kv[0] & (cap - 1), kv[0]))
    _AVAIL[key] = out
    return out


def pick(rng, entries):
    total = sum(WEIGHT[e] for e, _ in entries)
    r = rng.next_int(total)
    for e, lvl in entries:
        r -= WEIGHT[e]
        if r < 0:
            return (e, lvl)
    raise AssertionError("WeightedPicker returned null")


def modified_level(rng, item, offer):
    ench = ITEMS[item][0] // 2
    ench = 1 + rng.next_int((ench >> 1) + 1) + rng.next_int((ench >> 1) + 1)
    v5 = ench + offer
    v6 = f32(f32(f32(rng.next_float() + rng.next_float()) - 1.0) * F015)
    v7 = int(f32(f32(v5 * f32(1.0 + v6)) + 0.5))
    return max(v7, 1)


def vanilla_entries(rng, item, offer, extra=()):
    """`EnchantmentHelper.getEnchantmentEntries(random, item, offer)`: [(id, level)] in pick order, or None."""
    v7 = modified_level(rng, item, offer)
    pool = available(v7, item, extra)
    if not pool:
        return None
    out = [pick(rng, pool)]
    v11 = v7
    while rng.next_int(50) <= v11:
        pool = [m for m in pool if all(compatible(o[0], m[0]) for o in out)]
        if pool:
            out.append(pick(rng, pool))
        v11 >>= 1
    return out


# --------------------------------------------------------------------------------------------------------------------
# Extension defaults (the reference config; the Rust config struct mirrors these names)

DEFAULTS = {
    # 5 anvil: a name change costs this many levels, flat (rename-only = the whole cost; combined = added), never scaled
    "anvil_rename_cost": 1,
    # 2.1 table cost
    "table_cost_min": 1, "table_cost_max": 10, "table_cost_offer_cap": 30,
    # 2.2 lapis per option
    "lapis": (1, 2, 3),
    # table.unbreaking-any: Unbreaking may roll at the table on every damageable item (swords, armour, bows, tools)
    "table_unbreaking_any": True,
    # 2.4 quality bias
    "bias_candidates": 3,  # K: candidate outcomes drawn with the vanilla generator
    "bias_beta_max": 2.0,  # beta at offer level >= bias_full_level
    "bias_start_level": 8,  # beta = 0 at and below this offer level (vanilla distribution)
    "bias_full_level": 30,
    "bias_exponent": 2,  # integer: beta(L) = beta_max * t^exponent, t = (L - start) / (full - start) clamped to [0, 1]
    "quality_level_exponent": 2,  # integer: (level / vanilla max)^this
    "quality_extra_bonus": 0.0,  # per enchantment after the first
    "quality_value": {  # enchantment identity value (usefulness) in the quality score
        0: 1.0, 1: 0.6, 2: 0.9, 3: 0.6, 4: 0.6, 5: 0.6, 6: 0.6, 7: 0.5,
        16: 1.0, 17: 0.6, 18: 0.4, 19: 0.5, 20: 0.8, 21: 1.0,
        32: 1.0, 33: 0.9, 34: 1.0, 35: 1.0, 48: 1.0, 49: 0.5, 50: 0.7, 51: 1.0,
    },
    # 3 above-vanilla roll (per 10000)
    "bonus_plus1_per10000": 100, "bonus_plus2_per10000": 10,
    "bonus_eligible": (0, 2, 16, 19, 32, 34, 48, 49),  # Prot, Feather, Sharp, Knock, Eff, Unb, Power, Punch
    # 4 power score
    "power_weight": {e: 1.0 for e in NAMES}, "power_k": 2.0,
    # 5 repair
    "m0": {"diamond": 4.0, "iron": 4.0, "gold": 4.0, "leather": 4.0, "planks": 4.0, "cobblestone": 4.0},
    "x0": 2.0,
    "mat_base_mult_slope": 1.0, "mat_growth_base": 1.08, "mat_growth_slope": 0.50,
    "xp_base_mult_slope": 1.0, "xp_growth_base": 1.04, "xp_growth_slope": 0.25,
    # 8 merges
    "merge_debt": 1.0, "mat_merge_growth": 0.04, "mat_merge_growth_max": 0.24,
    "xp_merge_growth": 0.02, "xp_merge_growth_max": 0.12,
}

# --------------------------------------------------------------------------------------------------------------------
# 2.1 cost


def table_cost(offer, c=DEFAULTS):
    """floor(1 + 9 * (L - 1) / 29 + 0.5) in integers: no ties exist (18 (L - 1) is even, 29 odd)."""
    lo, hi, cap = c["table_cost_min"], c["table_cost_max"], c["table_cost_offer_cap"]
    L = min(max(offer, 1), cap)
    num = 2 * ((cap - 1) * lo + (hi - lo) * (L - 1)) + (cap - 1)
    return num // (2 * (cap - 1))


# --------------------------------------------------------------------------------------------------------------------
# 2.4 quality bias


def ipow(x, n):
    """x^n by repeated multiplication (bit-identical in Rust: no libm pow)."""
    r = 1.0
    for _ in range(n):
        r *= x
    return r


def quality(ents, c=DEFAULTS):
    g = c["quality_level_exponent"]
    q = 0.0
    for e, lvl in ents:  # plain left-to-right adds: Python >= 3.12's sum() of floats is compensated (not what Rust does)
        q += c["quality_value"][e] * ipow(lvl / MAX_LEVEL[e], g)
    return q + c["quality_extra_bonus"] * (len(ents) - 1)


def beta(offer, c=DEFAULTS):
    s, f = c["bias_start_level"], c["bias_full_level"]
    t = min(max((offer - s) / (f - s), 0.0), 1.0)
    return c["bias_beta_max"] * ipow(t, c["bias_exponent"])


def biased_entries(rng, item, offer, c=DEFAULTS):
    """K candidates from the vanilla generator (same Random, one after another), then one weighted pick:
    weight_i = max(1, floor(1024 * exp(beta(L) * (q_i - q_max)))), nextInt(sum). beta = 0 -> uniform pick of iid
    candidates = the vanilla distribution exactly (the draws differ, the law does not)."""
    k = c["bias_candidates"]
    extra = (34,) if c["table_unbreaking_any"] else ()  # Rust: enchantment_entries_as(.., extra) in table::generate
    cands = [vanilla_entries(rng, item, offer, extra) for _ in range(k)]
    live = [x for x in cands if x is not None]
    if not live:
        return None  # nothing enchantable at this level: the click fails as in vanilla, nothing is consumed
    if k == 1:
        return cands[0]  # K = 1: vanilla, no selection draw
    b = beta(offer, c)
    qs = [quality(x, c) if x is not None else None for x in cands]
    qm = max(q for q in qs if q is not None)
    ws = [0 if q is None else max(1, int(1024.0 * 2.0 ** (b * (q - qm) * LOG2E))) for q in qs]  # Rust: soft_math::exp2
    r = rng.next_int(sum(ws))
    for x, w in zip(cands, ws):
        r -= w
        if r < 0:
            return x
    raise AssertionError


# --------------------------------------------------------------------------------------------------------------------
# 3 above-vanilla roll


def bonus_roll(rng, ents, c=DEFAULTS):
    """Returns (entries, bonus) where bonus is 0, 1 or 2. Draws nothing unless an eligible enchantment sits at its
    vanilla maximum; then nextInt(10000), and nextInt(count) only when a bonus is granted."""
    elig = [i for i, (e, lvl) in enumerate(ents) if e in c["bonus_eligible"] and lvl == MAX_LEVEL[e]]
    if not elig:
        return ents, 0
    r = rng.next_int(10000)
    p2, p1 = c["bonus_plus2_per10000"], c["bonus_plus1_per10000"]
    plus = 2 if r < p2 else 1 if r < p2 + p1 else 0
    if plus == 0:
        return ents, 0
    i = elig[0] if len(elig) == 1 else elig[rng.next_int(len(elig))]
    out = list(ents)
    out[i] = (out[i][0], out[i][1] + plus)
    return out, plus


# --------------------------------------------------------------------------------------------------------------------
# 4 power score


def power(ents, c=DEFAULTS):
    s = 0.0
    for e, lvl in ents:  # plain left-to-right adds (see quality)
        s += c["power_weight"][e] * ipow(lvl / MAX_LEVEL[e], 2)
    return s, s / (s + c["power_k"])


# --------------------------------------------------------------------------------------------------------------------
# 5 repair quote: integer cumulative price, debt in micro-bars

LOG2E = 1.0 / math.log(2.0)
LN2 = math.log(2.0)
MICRO = 1_000_000  # debt unit: 1e-6 of a full durability bar
SCALE = 1 << 20  # price unit: 2^-20 of a material unit / level
PRICE_LIMIT = float(1 << 53)  # beyond this the f64 price is not exact: quote = unaffordable


def growth(P, merges, kind, c=DEFAULTS):
    if kind == "mat":
        g = c["mat_growth_base"] + c["mat_growth_slope"] * (1 - P)
        return g + min(merges * c["mat_merge_growth"], c["mat_merge_growth_max"])
    g = c["xp_growth_base"] + c["xp_growth_slope"] * (1 - P)
    return g + min(merges * c["xp_merge_growth"], c["xp_merge_growth_max"])


def base_k(P, kind, material="diamond", c=DEFAULTS):
    if kind == "mat":
        return c["m0"][material] * (1 + c["mat_base_mult_slope"] * P)
    return c["x0"] * (1 + c["xp_base_mult_slope"] * P)


def price(q_micro, k, g):
    """F(q) = floor(SCALE * k * (g^(q / MICRO) - 1) / (g - 1)); None when not representable. Monotone non-decreasing
    in q (every IEEE step is monotone; Rust: g^x = soft_math::exp2(x * strict_math::log(g) / LN2))."""
    x = q_micro / MICRO
    v = SCALE * k * (2.0 ** (x * (math.log(g) / LN2)) - 1.0) / (g - 1.0)
    if not v < PRICE_LIMIT:
        return None
    return int(math.floor(v))


def debt_delta(restored, max_damage):
    """ceil(restored * MICRO / max_damage) micro-bars (integer)."""
    return (restored * MICRO + max_damage - 1) // max_damage


def quote(q_micro, restored, max_damage, k, g):
    """Units (materials or levels) for restoring `restored` points at debt q: max(1, ceil((F(q + d) - F(q)) / SCALE)).
    None = unaffordable (beyond the numeric limit)."""
    if restored <= 0:
        return 0
    a = price(q_micro, k, g)
    b = price(q_micro + debt_delta(restored, max_damage), k, g)
    if a is None or b is None:
        return None
    return max(1, -(-(b - a) // SCALE))


def float_curve(Q, d, g):
    return (g ** (Q + d) - g ** Q) / (g - 1)


# --------------------------------------------------------------------------------------------------------------------
# reports


def fmt_set(ents):
    if not ents:
        return "(none)"
    return " + ".join(f"{SHORT[e]} {ROMAN[l] if l < len(ROMAN) else l}" for e, l in sorted(ents))


def sample(item, offer, n, seed, biased, c=DEFAULTS, bonus=False):
    rng = JavaRandom(seed)
    cnt = Counter()
    bon = Counter()
    for _ in range(n):
        ents = biased_entries(rng, item, offer, c) if biased else vanilla_entries(rng, item, offer)
        if ents is None:
            cnt[()] += 1
            continue
        if bonus:
            ents, b = bonus_roll(rng, ents, c)
            bon[b] += 1
        cnt[tuple(sorted(ents))] += 1
    return cnt, bon


def stats(cnt, n, c=DEFAULTS):
    singles = sum(v for k, v in cnt.items() if len(k) == 1)
    mean_n = sum(len(k) * v for k, v in cnt.items()) / n
    mean_q = sum(quality(list(k), c) * v for k, v in cnt.items() if k) / n
    mean_p = sum(power(list(k), c)[1] * v for k, v in cnt.items() if k) / n
    return singles / n, mean_n, mean_q, mean_p


def worst_single(item):
    return {"diamond_pickaxe": ((32, 3),), "diamond_sword": ((16, 3),), "diamond_chestplate": ((0, 3),),
            "bow": ((48, 3),)}.get(item)


def cmd_costs(a):
    print("| offer L | vanilla 1.6.4 levels (required = consumed) | extension levels | lapis (option 1/2/3) |")
    print("|---:|---:|---:|---|")
    for L in range(1, 31):
        print(f"| {L} | {L} | {table_cost(L)} | 1 / 2 / 3 |")
    costs = [table_cost(L) for L in range(1, 31)]
    assert costs[0] == 1 and costs[-1] == 10 and all(x <= y for x, y in zip(costs, costs[1:]))
    for L in range(1, 31):  # the float formula agrees (no ties)
        assert table_cost(L) == math.floor(1 + 9 * (L - 1) / 29 + 0.5)


def cmd_dist(a, c=DEFAULTS):
    items = a.items or ["diamond_pickaxe", "diamond_sword", "diamond_chestplate", "bow"]
    for item in items:
        for offer in (5, 15, 30):
            rows = []
            for biased in (False, True):
                cnt, _ = sample(item, offer, a.n, a.seed, biased, c)
                rows.append(cnt)
            print(f"\n#### {item}, offer level {offer} (n = {a.n} each)\n")
            print("| | vanilla | biased |")
            print("|---|---:|---:|")
            sv = stats(rows[0], a.n, c)
            sb = stats(rows[1], a.n, c)
            print(f"| single enchantment | {100*sv[0]:.2f} % | {100*sb[0]:.2f} % |")
            print(f"| mean enchantments | {sv[1]:.2f} | {sb[1]:.2f} |")
            print(f"| mean quality | {sv[2]:.3f} | {sb[2]:.3f} |")
            print(f"| mean power P | {sv[3]:.3f} | {sb[3]:.3f} |")
            ws = worst_single(item)
            if ws:
                print(f"| only {fmt_set(ws)} | {100*rows[0][ws]/a.n:.2f} % | {100*rows[1][ws]/a.n:.2f} % |")
            top = Counter()
            for k in set(rows[0]) | set(rows[1]):
                top[k] = rows[0][k] + rows[1][k]
            print(f"\nTop outcomes:\n\n| outcome | vanilla | biased |\n|---|---:|---:|")
            for k, _ in top.most_common(a.top):
                print(f"| {fmt_set(k)} | {100*rows[0][k]/a.n:.2f} % | {100*rows[1][k]/a.n:.2f} % |")
            sys.stdout.flush()


def cmd_tune(a):
    """Grid over K and beta_max at offer 30 on a diamond pickaxe: 'Efficiency III only', 'Efficiency IV only', weak
    singles (quality < 0.7), all singles, strong singles (quality >= 0.7), mean count, mean quality, top outcome share."""
    print("| K | beta_max | Eff III only | Eff IV only | weak singles | singles | strong singles | mean n | mean quality "
          "| top outcome |")
    print("|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|")
    grid = [(1, 0.0)] + [(k, bm) for k in (2, 3, 4) for bm in (1.0, 1.5, 2.0, 3.0, 4.0)]
    for k, bm in grid:
        c = dict(DEFAULTS, bias_candidates=k, bias_beta_max=bm)
        cnt, _ = sample("diamond_pickaxe", 30, a.n, a.seed, True, c)
        s = stats(cnt, a.n, c)
        weak = sum(v for kk, v in cnt.items() if len(kk) == 1 and quality(list(kk), c) < 0.7)
        strong = sum(v for kk, v in cnt.items() if len(kk) == 1 and quality(list(kk), c) >= 0.7)
        top = cnt.most_common(1)[0][1]
        pct = lambda v: f"{100 * v / a.n:.2f} %"
        print(f"| {k} | {bm} | {pct(cnt[((32, 3),)])} | {pct(cnt[((32, 4),)])} | {pct(weak)} | {100*s[0]:.2f} % "
              f"| {pct(strong)} | {s[1]:.2f} | {s[2]:.3f} | {pct(top)} |")
        sys.stdout.flush()


def cmd_bonus(a, c=DEFAULTS):
    print("| item (offer 30) | generator | eligible at max | +1 | +2 | bonus per enchant |")
    print("|---|---|---:|---:|---:|---:|")
    for item in ["diamond_pickaxe", "iron_pickaxe", "gold_pickaxe", "diamond_sword", "diamond_chestplate",
                 "diamond_boots", "bow"]:
        for biased in (False, True):
            rng = JavaRandom(a.seed)
            elig = p1 = p2 = 0
            for _ in range(a.n):
                ents = biased_entries(rng, item, 30, c) if biased else vanilla_entries(rng, item, 30)
                if ents is None:
                    continue
                if any(e in c["bonus_eligible"] and l == MAX_LEVEL[e] for e, l in ents):
                    elig += 1
                _, b = bonus_roll(rng, ents, c)
                p1 += b == 1
                p2 += b == 2
            print(f"| {item} | {'biased' if biased else 'vanilla'} | {100*elig/a.n:.1f} % | {100*p1/a.n:.3f} % "
                  f"| {100*p2/a.n:.3f} % | 1 in {a.n/max(1,p1+p2):.0f} |")
            sys.stdout.flush()
    # the roll itself, conditional on eligibility: exact frequencies over a long run of the draw
    rng = JavaRandom(a.seed)
    n = 1_000_000
    got = Counter()
    for _ in range(n):
        got[bonus_roll(rng, [(34, 3)], c)[1]] += 1
    print(f"\nConditional roll check (n = {n}, Unbreaking III): none {100*got[0]/n:.3f} %, +1 {100*got[1]/n:.3f} %, "
          f"+2 {100*got[2]/n:.3f} % (config 98.9 / 1.0 / 0.1)")


POWER_SETS = [
    ("unenchanted", []),
    ("Efficiency II (light)", [(32, 2)]),
    ("Efficiency III", [(32, 3)]),
    ("Efficiency IV + Unbreaking III (typical level-30)", [(32, 4), (34, 3)]),
    ("Efficiency V + Unbreaking III + Fortune III (heavy)", [(32, 5), (34, 3), (35, 3)]),
    ("Sharpness V + Knockback II + Fire Aspect II + Looting III (god sword)", [(16, 5), (19, 2), (20, 2), (21, 3)]),
    ("Prot IV + Feather IV + (none else possible) boots", [(0, 4), (2, 4)]),
    ("Efficiency V + Unbreaking IV + Fortune III (exceptional +1)", [(32, 5), (34, 4), (35, 3)]),
    ("Efficiency V + Unbreaking V + Fortune III (exceptional +2)", [(32, 5), (34, 5), (35, 3)]),
    ("Efficiency VII + Unbreaking III + Fortune III (exceptional +2)", [(32, 7), (34, 3), (35, 3)]),
]


def cmd_power(a, c=DEFAULTS):
    print("| set | S | P | material growth | XP growth | first full bar: diamonds / levels |")
    print("|---|---:|---:|---:|---:|---:|")
    for name, ents in POWER_SETS:
        s, P = power(ents, c)
        gm, gx = growth(P, 0, "mat", c), growth(P, 0, "xp", c)
        print(f"| {name} | {s:.3f} | {P:.3f} | {gm:.3f} | {gx:.3f} | {base_k(P, 'mat', c=c):.2f} / "
              f"{base_k(P, 'xp', c=c):.2f} |")


REPAIR_CASES = [
    ("unenchanted", [], 0),
    ("light (Eff III)", [(32, 3)], 0),
    ("heavy (Eff V Unb III Fort III)", [(32, 5), (34, 3), (35, 3)], 0),
    ("exceptional (Eff V Unb V Fort III)", [(32, 5), (34, 5), (35, 3)], 0),
    ("heavy, 1 merge", [(32, 5), (34, 3), (35, 3)], 1),
    ("heavy, 3 merges", [(32, 5), (34, 3), (35, 3)], 3),
    ("heavy, 6 merges (penalty cap)", [(32, 5), (34, 3), (35, 3)], 6),
]


def full_repairs(ents, merges, kind, n=16, item="diamond_pickaxe", c=DEFAULTS):
    """Cost of the (Q+1)-th full repair from 0 to max durability, Q = 0..n-1 (debt starts at merge debt)."""
    D = ITEMS[item][2]
    _, P = power(ents, c)
    k = base_k(P, kind, ITEMS[item][3], c)
    g = growth(P, merges, kind, c)
    q = int(round(merges * c["merge_debt"] * MICRO))
    out = []
    for _ in range(n):
        out.append(quote(q, D, D, k, g))
        q += debt_delta(D, D)
    return out


def cmd_repair(a, c=DEFAULTS):
    for kind, unit in (("mat", "diamonds"), ("xp", "levels")):
        print(f"\n#### {unit} per full repair of a diamond pickaxe (repair number Q + 1, debt Q before it)\n")
        hdr = "| Q | " + " | ".join(name for name, _, _ in REPAIR_CASES) + " |"
        print(hdr)
        print("|---:" * (len(REPAIR_CASES) + 1) + "|")
        tables = [full_repairs(e, m, kind, 16, c=c) for _, e, m in REPAIR_CASES]
        for q in range(16):
            print(f"| {q} | " + " | ".join("unaffordable" if t[q] is None else str(t[q]) for t in tables) + " |")
        cums = []
        for t in tables:
            s, cum = 0, []
            for v in t:
                s += v if v is not None else 10 ** 18
                cum.append(s)
            cums.append(cum)
        print("| total 16 | " + " | ".join(str(cm[-1]) for cm in cums) + " |")
        # crossover vs unenchanted: first repair where the case is cheaper, and where the running total is cheaper
        base, base_c = tables[0], cums[0]
        for (name, _, _), t, cm in zip(REPAIR_CASES[1:], tables[1:], cums[1:]):
            per = next((q for q in range(16) if t[q] < base[q]), None)
            tot = next((q for q in range(16) if cm[q] < base_c[q]), None)
            print(f"- {unit}: {name}: per-repair cheaper than unenchanted from repair Q = {per}, "
                  f"running total from Q = {tot}")


def cmd_split(a, c=DEFAULTS):
    """Random items, random debts, random splits of one repair into 2..6 pieces: the split total must never be below
    the single quote, and the debt after must be >= the single repair's debt."""
    rnd = pyrandom.Random(a.seed)
    viol = 0
    worst_saving_naive = 0
    trials = a.n
    for _ in range(trials):
        item = rnd.choice(["diamond_pickaxe", "iron_pickaxe", "gold_pickaxe", "diamond_chestplate", "diamond_helmet"])
        D = ITEMS[item][2]
        P = rnd.random() * 0.8
        merges = rnd.randrange(0, 8)
        kind = rnd.choice(["mat", "xp"])
        k = base_k(P, kind, c=c)
        g = growth(P, merges, kind, c)
        q0 = rnd.randrange(0, 12 * MICRO)
        total = rnd.randrange(1, D + 1)
        single = quote(q0, total, D, k, g)
        parts = sorted(rnd.sample(range(1, total), min(rnd.randrange(1, 6), total - 1))) if total > 1 else []
        pieces = [y - x for x, y in zip([0] + parts, parts + [total])]
        q, split = q0, 0
        for p in pieces:
            v = quote(q, p, D, k, g)
            split += v
            q += debt_delta(p, D)
        if split < single or q < q0 + debt_delta(total, D):
            viol += 1
        # naive model for contrast: per-piece float curve, debt rounded DOWN to micro-bars, ceil per piece
        qf = q0
        naive = 0
        for p in pieces:
            naive += max(1, math.ceil(k * float_curve(qf / MICRO, p / D, g) - 1e-12))
            qf += (p * MICRO) // D
        single_f = max(1, math.ceil(k * float_curve(q0 / MICRO, total / D, g) - 1e-12))
        worst_saving_naive = max(worst_saving_naive, single_f - naive)
    print(f"split trials: {trials}; violations of 'splitting is never cheaper' with the integer price: {viol}")
    print(f"(naive float model, debt floored: largest saving from splitting = {worst_saving_naive} units)")
    # exhaustive small case: every 2-way split of every restoration on a 32-durability gold pickaxe
    D = 32
    for P in (0.0, 0.3, 0.7):
        for kind in ("mat", "xp"):
            k, g = base_k(P, kind, c=c), growth(P, 0, kind, c)
            for q0 in range(0, 8 * MICRO, MICRO // 3):
                for t in range(2, D + 1):
                    s = quote(q0, t, D, k, g)
                    for x in range(1, t):
                        v = quote(q0, x, D, k, g) + quote(q0 + debt_delta(x, D), t - x, D, k, g)
                        assert v >= s, (P, kind, q0, t, x)
    print("exhaustive 2-way splits on a gold pickaxe (D = 32, P in {0, 0.3, 0.7}, debts 0..8 bars): no violation")


def cmd_overflow(a, c=DEFAULTS):
    print("| case | kind | first Q where a full bar > 2304 units (a full inventory) | > 2^31-1 | unaffordable (> 2^53 price) |")
    print("|---|---|---:|---:|---:|")
    D = 1561
    for name, ents, m in REPAIR_CASES:
        _, P = power(ents, c)
        for kind in ("mat", "xp"):
            k, g = base_k(P, kind, c=c), growth(P, m, kind, c)
            first_inv = first_int = first_inf = None
            for q in range(0, 2000):
                v = quote(q * MICRO, D, D, k, g)
                if v is None:
                    first_inf = q
                    break
                if first_inv is None and v > 2304:
                    first_inv = q
                if first_int is None and v > 2**31 - 1:
                    first_int = q
            print(f"| {name} | {kind} | {first_inv} | {first_int} | {first_inf} |")


def cmd_golden(a, c=DEFAULTS):
    """Cross-implementation goldens for the Rust slices (ENCH-2/3/5): one line per case."""
    items = {"diamond_pickaxe": 278, "iron_pickaxe": 257, "gold_pickaxe": 285, "diamond_sword": 276,
             "diamond_chestplate": 311, "diamond_boots": 313, "bow": 261}
    c = dict(c, table_unbreaking_any=False)  # the golden file pins the 1.6.4-only table; the rework default is on
    for name, iid in items.items():
        for offer in (1, 5, 15, 22, 30):
            rng = JavaRandom(a.seed * 1000 + iid * 31 + offer)
            for _ in range(200):
                ents = biased_entries(rng, name, offer, c)
                ents, b = bonus_roll(rng, ents, c) if ents else (ents, 0)
                tail = ",".join(f"{e}:{l}" for e, l in ents or [])
                print(f"ench {iid} {offer} {b} {tail}")
    rnd = pyrandom.Random(a.seed)
    for _ in range(500):
        D = rnd.choice([32, 59, 131, 250, 1561, 363, 528, 429])
        P = rnd.random() * 0.8
        m = rnd.randrange(0, 8)
        kind = rnd.choice(["mat", "xp"])
        k, g = base_k(P, kind, c=c), growth(P, m, kind, c)
        q = rnd.randrange(0, 20 * MICRO)
        r = rnd.randrange(1, D + 1)
        print(f"quote {D} {P!r} {m} {kind} {q} {r} {quote(q, r, D, k, g)}")


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("section", choices=["costs", "dist", "tune", "bonus", "power", "repair", "split", "overflow", "golden", "all"])
    ap.add_argument("-n", type=int, default=100_000)
    ap.add_argument("--seed", type=int, default=164)
    ap.add_argument("--top", type=int, default=8)
    ap.add_argument("--items", nargs="*")
    a = ap.parse_args()
    secs = ["costs", "power", "repair", "split", "overflow", "bonus", "dist"] if a.section == "all" else [a.section]
    for s in secs:
        print(f"\n### {s}\n")
        globals()["cmd_" + s](a)


if __name__ == "__main__":
    main()
