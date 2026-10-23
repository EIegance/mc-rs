use super::*;
use crate::nbt::{self, NamedCompound};
use mc_jvm::JString;

const GOLDEN: &str = include_str!("../../../tests/ench_quote_golden.txt");
const DIAMOND: usize = 0;

/// xorshift64*: the tests need random inputs, not good ones.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

#[test]
fn golden_quotes_equal_the_script() {
    // `python -I tools/scripts/ench_sim.py golden | grep '^quote'`: `quote D P merges kind q r units`
    // (tools/scripts/test_ench_sim.py checks the file against the script)
    let cfg = EnchConfig::default();
    let mut n = 0;
    for line in GOLDEN.lines() {
        let f: Vec<&str> = line.split(' ').collect();
        assert_eq!(f.len(), 8, "{line}");
        assert_eq!(f[0], "quote");
        let d: i32 = f[1].parse().unwrap();
        let p: f64 = f[2].parse().unwrap();
        let merges: i32 = f[3].parse().unwrap();
        let kind = if f[4] == "mat" { Kind::Material } else { Kind::Xp };
        let q: i64 = f[5].parse().unwrap();
        let r: i32 = f[6].parse().unwrap();
        let expected = if f[7] == "None" { Quote::Unaffordable } else { Quote::Units(f[7].parse().unwrap()) };
        let curve = Curve::new(&cfg, kind, DIAMOND, p, merges);
        assert_eq!(quote_at(&curve, q, r, d), expected, "{line}");
        n += 1;
    }
    assert_eq!(n, 500);
}

/// One row of design 4.6: (name, P, merges, diamonds per full repair Q = 0..15, levels per full repair).
type Row = (&'static str, f64, i32, [i64; 16], [i64; 16]);
const ROWS: [Row; 7] = [
    ("unenchanted", 0.0, 0, [4, 7, 10, 16, 25, 40, 63, 99, 156, 246, 388, 613, 969, 1530, 2417, 3819], [2, 3, 4, 5, 6, 8, 10, 12, 16, 20, 26, 33, 43, 55, 71, 92]),
    ("light", 0.15254237288135594, 0, [5, 7, 11, 16, 24, 36, 54, 81, 121, 182, 273, 410, 617, 927, 1394, 2096], [3, 3, 4, 5, 6, 8, 9, 12, 14, 18, 22, 28, 35, 43, 54, 67]),
    ("heavy", 0.6, 0, [7, 9, 11, 14, 18, 22, 29, 37, 47, 60, 76, 97, 124, 159, 203, 260], [4, 4, 5, 5, 6, 7, 8, 9, 10, 11, 12, 14, 16, 18, 21, 23]),
    ("exceptional", 0.7049180327868853, 0, [7, 9, 11, 13, 16, 20, 24, 29, 36, 44, 53, 66, 80, 99, 121, 148], [4, 4, 5, 5, 6, 6, 7, 8, 9, 9, 11, 12, 13, 14, 16, 18]),
    ("heavy, 1 merge", 0.6, 1, [9, 12, 15, 20, 26, 34, 45, 59, 78, 103, 136, 180, 237, 313, 412, 544], [4, 5, 5, 6, 7, 8, 10, 11, 13, 15, 17, 19, 23, 26, 30, 35]),
    ("heavy, 3 merges", 0.6, 3, [18, 25, 35, 49, 68, 95, 133, 186, 260, 363, 508, 712, 996, 1394, 1952, 2733], [6, 7, 8, 10, 12, 14, 17, 20, 24, 29, 35, 42, 50, 60, 71, 86]),
    ("heavy, 6 merges", 0.6, 6, [79, 120, 183, 278, 422, 641, 974, 1480, 2250, 3419, 5197, 7899, 12006, 18248, 27737, 42160], [13, 17, 21, 26, 33, 41, 52, 65, 82, 103, 130, 163, 206, 259, 326, 411]),
];

#[test]
fn repair_tables_of_the_design_through_the_state_api() {
    // diamond pickaxe, D = 1561: the (Q + 1)-th full repair, the debt of the merges first (design 4.6)
    let cfg = EnchConfig::default();
    for (name, p, merges, mat, xp) in ROWS {
        let mut state = RepairState::default();
        for _ in 0..merges {
            state.add_merge(&cfg);
        }
        for q in 0..16 {
            let m = quote(&cfg, &state, Kind::Material, DIAMOND, p, 1561, 1561);
            let x = quote(&cfg, &state, Kind::Xp, DIAMOND, p, 1561, 1561);
            assert_eq!((m.units(), x.units()), (Some(mat[q]), Some(xp[q])), "{name} repair {q}");
            state.add_repair_debt(debt_delta(1561, 1561));
        }
        assert_eq!(state.repair_debt, 16 * 1_000_000);
        assert_eq!(state.merge_count, merges);
    }
}

#[test]
fn overflow_table_of_the_design() {
    // 4.7: first Q (debt in whole bars, merges only in the growth) where a full bar costs > 2304, > 2^31 - 1, is unaffordable
    const NONE: i64 = -1;
    let rows: [(f64, i32, Kind, i64, i64, i64); 14] = [
        (0.0, 0, Kind::Material, 14, 44, 45),
        (0.0, 0, Kind::Xp, 28, NONE, 82),
        (0.15254237288135594, 0, Kind::Material, 16, 49, 50),
        (0.15254237288135594, 0, Kind::Xp, 31, NONE, 91),
        (0.6, 0, Kind::Material, 24, NONE, 79),
        (0.6, 0, Kind::Xp, 51, NONE, 150),
        (0.7049180327868853, 0, Kind::Material, 29, NONE, 94),
        (0.7049180327868853, 0, Kind::Xp, 61, NONE, 180),
        (0.6, 1, Kind::Material, 22, NONE, 71),
        (0.6, 1, Kind::Xp, 45, NONE, 133),
        (0.6, 3, Kind::Material, 18, NONE, 59),
        (0.6, 3, Kind::Xp, 37, NONE, 110),
        (0.6, 6, Kind::Material, 15, 47, 48),
        (0.6, 6, Kind::Xp, 29, NONE, 88),
    ];
    let cfg = EnchConfig::default();
    for (p, merges, kind, inv, int, inf) in rows {
        let curve = Curve::new(&cfg, kind, DIAMOND, p, merges);
        let (mut a, mut b, mut c) = (NONE, NONE, NONE);
        for q in 0..2000i64 {
            match quote_at(&curve, q * MICRO, 1561, 1561) {
                Quote::Unaffordable => {
                    c = q;
                    break;
                }
                Quote::Units(u) => {
                    if a == NONE && u > 2304 {
                        a = q;
                    }
                    if b == NONE && u > i64::from(i32::MAX) {
                        b = q;
                    }
                }
            }
        }
        assert_eq!((a, b, c), (inv, int, inf), "P {p} merges {merges} {kind:?}");
    }
}

#[test]
fn unaffordable_is_not_a_cap_and_never_overflows() {
    let cfg = EnchConfig::default();
    // far beyond the last affordable debt: no panic, no wrap, Unaffordable
    for debt in [i32::MAX, i32::MAX - 5, 100 * 1_000_000, 2_000_000_000] {
        let state = RepairState { repair_debt: debt, merge_debt: i32::MAX, merge_count: i32::MAX };
        for kind in [Kind::Material, Kind::Xp] {
            assert_eq!(quote(&cfg, &state, kind, DIAMOND, 0.99, 1561, 1561), Quote::Unaffordable);
            assert_eq!(quote(&cfg, &state, kind, DIAMOND, 0.0, 1, 1561), Quote::Unaffordable);
        }
        let r = max_restorable(&cfg, &state, DIAMOND, 0.5, 1000, 1561, i64::MAX);
        assert_eq!((r.restored, r.debt), (0, 0));
    }
    // a huge but representable quote is offered as it is (no hidden gameplay cap): unenchanted pickaxe, debt 40 bars
    let state = RepairState { repair_debt: 40 * 1_000_000, merge_debt: 0, merge_count: 0 };
    let u = quote(&cfg, &state, Kind::Material, DIAMOND, 0.0, 1561, 1561).units().expect("representable");
    assert!(u > 100_000_000, "{u}");
    assert_eq!(Quote::Units(u).clamped_i32(), Some(u as i32));
    assert_eq!(Quote::Units(i64::MAX).clamped_i32(), Some(i32::MAX));
    assert!(!Quote::Units(u).payable_with(2304));
    assert!(!Quote::Unaffordable.payable_with(i64::MAX));
    assert_eq!(Quote::Unaffordable.clamped_i32(), None);
}

fn pieces(rng: &mut Rng, total: i32) -> Vec<i32> {
    let mut cuts: Vec<i32> = (0..rng.below(5)).map(|_| 1 + rng.below((total - 1).max(1) as u64) as i32).filter(|c| *c < total).collect();
    cuts.sort_unstable();
    cuts.dedup();
    let mut out = Vec::new();
    let mut prev = 0;
    for c in cuts {
        out.push(c - prev);
        prev = c;
    }
    out.push(total - prev);
    out
}

#[test]
fn splitting_is_never_cheaper_random() {
    let cfg = EnchConfig::default();
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let durabilities = [32, 59, 131, 250, 1561, 363, 528, 429, 33, 2];
    let (mut violations, mut unaff) = (0, 0);
    for _ in 0..100_000 {
        let d = durabilities[rng.below(durabilities.len() as u64) as usize];
        let p = rng.unit() * 0.8;
        let merges = rng.below(8) as i32;
        let kind = if rng.below(2) == 0 { Kind::Material } else { Kind::Xp };
        let curve = Curve::new(&cfg, kind, DIAMOND, p, merges);
        // mostly affordable debts, now and then deep into the unaffordable range
        let q0 = if rng.below(50) == 0 { rng.below(200 * MICRO as u64) as i64 } else { rng.below(12 * MICRO as u64) as i64 };
        let total = 1 + rng.below(d as u64) as i32;
        let single = quote_at(&curve, q0, total, d);
        let single_debt = q0 + debt_delta(total, d);
        let (mut q, mut sum, mut broke) = (q0, 0i64, false);
        for r in pieces(&mut rng, total) {
            assert!(r >= 1);
            match quote_at(&curve, q, r, d) {
                Quote::Units(u) => sum += u,
                Quote::Unaffordable => broke = true,
            }
            q += debt_delta(r, d);
        }
        if q < single_debt {
            violations += 1;
        }
        match single {
            // a split may only be unaffordable (infinitely dear) or at least as dear
            Quote::Units(s) => {
                if !broke && sum < s {
                    violations += 1;
                }
            }
            Quote::Unaffordable => {
                if !broke {
                    violations += 1;
                }
                unaff += 1;
            }
        }
    }
    assert_eq!(violations, 0, "splitting a repair was cheaper");
    assert!(unaff > 100, "the unaffordable range is exercised ({unaff})");
}

#[test]
fn splitting_is_never_cheaper_exhaustive_gold_pickaxe() {
    // every 2-way split of every restoration on D = 32, P in {0, 0.3, 0.7}, debts 0..8 bars (the script's exhaustive case)
    let cfg = EnchConfig::default();
    let d = 32;
    for p in [0.0, 0.3, 0.7] {
        for kind in [Kind::Material, Kind::Xp] {
            let curve = Curve::new(&cfg, kind, 2, p, 0);
            let mut q0 = 0;
            while q0 < 8 * MICRO {
                for t in 2..=d {
                    let s = quote_at(&curve, q0, t, d).units().unwrap();
                    for x in 1..t {
                        let a = quote_at(&curve, q0, x, d).units().unwrap();
                        let b = quote_at(&curve, q0 + debt_delta(x, d), t - x, d).units().unwrap();
                        assert!(a + b >= s, "P {p} {kind:?} q {q0} total {t} split {x}: {a} + {b} < {s}");
                    }
                }
                q0 += MICRO / 3;
            }
        }
    }
}

#[test]
fn price_is_monotone_over_the_debt() {
    let cfg = EnchConfig::default();
    let mut rng = Rng(7);
    for _ in 0..300 {
        let curve = Curve::new(&cfg, if rng.below(2) == 0 { Kind::Material } else { Kind::Xp }, DIAMOND, rng.unit(), rng.below(9) as i32);
        let mut q = 0i64;
        let mut last = Some(0i64);
        for _ in 0..4000 {
            q += rng.below(60_000) as i64;
            let now = curve.price(q);
            match (last, now) {
                (Some(a), Some(b)) => assert!(a <= b, "F({q}) fell: {a} > {b}"),
                (None, Some(_)) => panic!("F became representable again at {q}"),
                _ => {}
            }
            last = now;
        }
    }
    // neighbouring debts (single micro-bar steps) around many magnitudes
    let curve = Curve::new(&cfg, Kind::Material, DIAMOND, 0.37, 2);
    for base in (0..30).map(|b| b * MICRO) {
        let mut last = curve.price(base).unwrap();
        for q in base + 1..base + 2000 {
            let now = curve.price(q).unwrap();
            assert!(last <= now);
            last = now;
        }
    }
}

#[test]
fn debt_delta_is_a_ceiling() {
    assert_eq!(debt_delta(0, 1561), 0);
    assert_eq!(debt_delta(1561, 1561), 1_000_000);
    assert_eq!(debt_delta(1, 1561), 641); // 640.6
    assert_eq!(debt_delta(1, 3), 333_334);
    assert_eq!(debt_delta(i32::MAX, 1), i64::from(i32::MAX) * 1_000_000);
    for d in [1, 2, 3, 32, 1561] {
        for r in 1..=d {
            let v = debt_delta(r, d);
            let exact = i64::from(r) * MICRO;
            assert!(v * i64::from(d) >= exact && (v - 1) * i64::from(d) < exact, "r {r} d {d}");
        }
    }
}

#[test]
fn zero_restoration_is_free_and_any_repair_costs_at_least_one() {
    let cfg = EnchConfig::default();
    let state = RepairState::default();
    for kind in [Kind::Material, Kind::Xp] {
        assert_eq!(quote(&cfg, &state, kind, DIAMOND, 0.3, 0, 100), Quote::Units(0));
        assert_eq!(quote(&cfg, &state, kind, DIAMOND, 0.3, 1, 1561), Quote::Units(1));
    }
    // a custom cheap material (m0 tiny) still pays one unit
    let cheap = EnchConfig { repair_m0: [0.001; 6], ..EnchConfig::default() };
    assert_eq!(quote(&cheap, &state, Kind::Material, DIAMOND, 0.0, 1561, 1561), Quote::Units(1));
}

#[test]
fn max_restorable_is_the_largest_payable_repair() {
    let cfg = EnchConfig::default();
    let mut rng = Rng(99);
    for _ in 0..400 {
        let d = [32, 59, 131, 250][rng.below(4) as usize];
        let damage = 1 + rng.below(d as u64) as i32;
        let p = rng.unit() * 0.8;
        let state = RepairState { repair_debt: rng.below(6 * MICRO as u64) as i32, merge_debt: rng.below(3 * MICRO as u64) as i32, merge_count: rng.below(5) as i32 };
        let have = rng.below(40) as i64;
        let got = max_restorable(&cfg, &state, DIAMOND, p, damage, d, have);
        // brute force
        let mut best = 0;
        for r in 1..=damage {
            if quote(&cfg, &state, Kind::Material, DIAMOND, p, r, d).payable_with(have) {
                best = r;
            }
        }
        assert_eq!(got.restored, best, "D {d} damage {damage} have {have}");
        assert_eq!(got.material, quote(&cfg, &state, Kind::Material, DIAMOND, p, best, d));
        assert_eq!(got.xp, quote(&cfg, &state, Kind::Xp, DIAMOND, p, best, d));
        assert_eq!(got.debt, if best > 0 { debt_delta(best, d) } else { 0 });
        assert!(got.material.payable_with(have));
        // restoring the whole damage with plenty of material is the whole damage
        let full = max_restorable(&cfg, &state, DIAMOND, p, damage, d, 1 << 40);
        assert_eq!(full.restored, damage);
    }
    // nothing placed, nothing restored
    let none = max_restorable(&cfg, &RepairState::default(), DIAMOND, 0.0, 100, 1561, 0);
    assert_eq!((none.restored, none.material, none.xp, none.debt), (0, Quote::Units(0), Quote::Units(0), 0));
    // no damage, nothing to restore
    assert_eq!(max_restorable(&cfg, &RepairState::default(), DIAMOND, 0.0, 0, 1561, 64).restored, 0);
}

#[test]
fn repeated_takes_cost_at_least_one_big_repair() {
    // the anvil holds 64 items: a repair needing more is done in takes; the sequence is never cheaper than the single quote
    let cfg = EnchConfig::default();
    let (d, p) = (1561, 0.6);
    let mut state = RepairState::default();
    let single = quote(&cfg, &state, Kind::Material, DIAMOND, p, d, d).units().unwrap();
    let mut spent = 0;
    let mut left = d;
    while left > 0 {
        let take = max_restorable(&cfg, &state, DIAMOND, p, left, d, 3);
        assert!(take.restored > 0);
        spent += take.material.units().unwrap();
        state.add_repair_debt(take.debt);
        left -= take.restored;
    }
    assert!(spent >= single, "{spent} < {single}");
    assert!(state.repair_debt >= 1_000_000);
}

// ---- persistence

fn pick() -> ItemStack {
    ItemStack::new(278, 1, 100)
}

#[test]
fn absent_compound_is_zero_and_zero_writes_nothing() {
    let mut stack = pick();
    assert_eq!(RepairState::read(&stack), RepairState::default());
    RepairState::default().write(&mut stack);
    assert!(stack.nbt.is_none(), "an item that never met the extended anvil carries no extra bytes");
    let mut tag = NbtCompound::new();
    RepairState::default().write_tag(&mut tag);
    assert!(tag.is_empty());
}

#[test]
fn state_round_trips_and_keeps_other_tags() {
    let cfg = EnchConfig::default();
    let mut stack = pick();
    let mut tag = NbtCompound::new();
    tag.put("RepairCost", Nbt::Int(7));
    stack.nbt = Some(tag);
    let mut st = RepairState::read(&stack);
    st.add_repair_debt(641);
    st.add_merge(&cfg);
    st.write(&mut stack);
    let tag = stack.nbt.as_ref().unwrap();
    assert_eq!(tag.get_int("RepairCost"), Some(7));
    let c = tag.get_compound("RustEnch").unwrap();
    assert!(matches!(c.get("V"), Some(Nbt::Byte(1))));
    assert_eq!(c.get_int("RepairDebt"), Some(641));
    assert_eq!(c.get_int("MergeDebt"), Some(1_000_000));
    assert_eq!(c.get_int("MergeCount"), Some(1));
    assert_eq!(RepairState::read(&stack), RepairState { repair_debt: 641, merge_debt: 1_000_000, merge_count: 1 });
    // an untagged stack gets a tag named "tag"
    let mut bare = pick();
    st.write(&mut bare);
    assert_eq!(bare.nbt.as_ref().unwrap().name, JString::from("tag"));
    assert_eq!(RepairState::read(&bare), st);
}

#[test]
fn additions_saturate_and_nothing_decreases() {
    let cfg = EnchConfig::default();
    let mut st = RepairState { repair_debt: i32::MAX - 10, merge_debt: i32::MAX - 10, merge_count: i32::MAX - 1 };
    st.add_repair_debt(1_000_000);
    st.add_merge(&cfg);
    st.add_merge(&cfg);
    assert_eq!(st, RepairState { repair_debt: i32::MAX, merge_debt: i32::MAX, merge_count: i32::MAX });
    st.add_repair_debt(i64::MAX);
    assert_eq!(st.repair_debt, i32::MAX);
    assert_eq!(st.q_micro(), 2 * i64::from(i32::MAX));
    // a negative delta (a bug elsewhere) cannot lower the debt
    let mut st = RepairState { repair_debt: 5, merge_debt: 0, merge_count: 0 };
    st.add_repair_debt(-3);
    assert_eq!(st.repair_debt, 5);
    // an operation that changes nothing writes the same values back
    let mut stack = pick();
    st.write(&mut stack);
    RepairState::read(&stack).write(&mut stack);
    assert_eq!(RepairState::read(&stack), st);
}

#[test]
fn merge_debt_follows_the_configuration() {
    let mut cfg = EnchConfig::default();
    assert_eq!(merge_debt_micro(&cfg), 1_000_000);
    cfg.merge_debt = 0.5;
    assert_eq!(merge_debt_micro(&cfg), 500_000);
    cfg.merge_debt = 0.0;
    let mut st = RepairState::default();
    st.add_merge(&cfg);
    assert_eq!(st, RepairState { repair_debt: 0, merge_debt: 0, merge_count: 1 });
    cfg.merge_debt = 1e12;
    assert_eq!(merge_debt_micro(&cfg), i64::from(i32::MAX));
    cfg.merge_debt = f64::NAN;
    assert_eq!(merge_debt_micro(&cfg), 0);
}

#[test]
fn malformed_data_reads_as_zero() {
    let mut tag = NbtCompound::new();
    let mut c = NbtCompound::new();
    c.put("RepairDebt", Nbt::Int(-5));
    c.put("MergeDebt", Nbt::String(JString::from("x")));
    c.put("MergeCount", Nbt::Long(3));
    tag.put("RustEnch", Nbt::Compound(c));
    assert_eq!(RepairState::read_tag(&tag), RepairState::default());
    let mut tag = NbtCompound::new();
    tag.put("RustEnch", Nbt::Int(3));
    assert_eq!(RepairState::read_tag(&tag), RepairState::default());
}

#[test]
fn state_survives_copy_split_clone_and_save_load() {
    let st = RepairState { repair_debt: 123_456, merge_debt: 2_000_000, merge_count: 2 };
    let mut stack = pick();
    st.write(&mut stack);
    // ItemStack.copy / clone / NbtCompound.copy (split and merge-into-stack copy the tag the same way)
    assert_eq!(RepairState::read(&stack.copy()), st);
    assert_eq!(RepairState::read(&stack.clone()), st);
    assert_eq!(RepairState::read_tag(&stack.nbt.as_ref().unwrap().copy()), st);
    // ItemStack.writeNbt -> bytes (region / player.dat / chest) -> read -> fromNbt
    let mut slot = NbtCompound::new();
    stack.write_nbt(&mut slot);
    let bytes = nbt::write(&NamedCompound { name: JString::from(""), compound: slot }).unwrap();
    let back = nbt::read(&bytes).unwrap().compound;
    let loaded = crate::chunk::read_item_stack_pub(&back).unwrap().expect("a registered item");
    assert_eq!(RepairState::read(&loaded), st);
    // the tag alone, as the item packets carry it
    let bytes = nbt::write_ref(&JString::from("tag"), stack.nbt.as_ref().unwrap()).unwrap();
    assert_eq!(RepairState::read_tag(&nbt::read(&bytes).unwrap().compound), st);
    // a second operation on the loaded copy adds to it
    let mut again = loaded.copy();
    let mut s2 = RepairState::read(&again);
    s2.add_repair_debt(10);
    s2.write(&mut again);
    assert_eq!(RepairState::read(&again).repair_debt, 123_466);
    assert_eq!(RepairState::read(&loaded), st, "the copy is independent");
}
