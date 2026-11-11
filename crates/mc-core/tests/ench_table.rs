//! ENCH-2: the table functions of `ench_ext` against the reference model (`tools/scripts/ench_sim.py`) and the design's numbers.

use mc_core::ench_ext::table::{beta, bonus_roll, generate, lapis_cost, quality, table_accepts, table_cost};
use mc_core::ench_ext::EnchConfig;
use mc_core::enchant::{self, Entry};
use mc_core::item::ItemStack;
use mc_jvm::JavaRandom;
use std::collections::BTreeMap;

const GOLDEN: &str = include_str!("ench_golden.txt");

const ITEMS: [(&str, i32); 7] = [
    ("diamond_pickaxe", 278),
    ("iron_pickaxe", 257),
    ("gold_pickaxe", 285),
    ("diamond_sword", 276),
    ("diamond_chestplate", 311),
    ("diamond_boots", 313),
    ("bow", 261),
];

fn e(id: i32, level: i32) -> Entry {
    Entry { id, level }
}

fn text(entries: &Option<Vec<Entry>>) -> String {
    entries.iter().flatten().map(|x| format!("{}:{}", x.id, x.level)).collect::<Vec<_>>().join(",")
}

fn key(entries: &[Entry]) -> Vec<(i32, i32)> {
    let mut v: Vec<(i32, i32)> = entries.iter().map(|x| (x.id, x.level)).collect();
    v.sort_unstable();
    v
}

#[test]
fn golden_lines_of_the_reference_model_are_reproduced_exactly() {
    // `python -I tools/scripts/ench_sim.py golden | grep '^ench '` (seed 164): 7 items x 5 offers x 200 rolls
    // the golden is the vanilla-model table: table.unbreaking-any off (its default is on)
    let cfg = EnchConfig { table_unbreaking_any: false, ..EnchConfig::default() };
    let mut lines = GOLDEN.lines();
    let mut n = 0;
    for (name, id) in ITEMS {
        for offer in [1, 5, 15, 22, 30] {
            let random = JavaRandom::new(164 * 1000 + i64::from(id) * 31 + i64::from(offer));
            for i in 0..200 {
                let picked = generate(&cfg, &random, id, offer);
                let (picked, bonus) = match picked {
                    Some(p) => {
                        let (p, b) = bonus_roll(&cfg, &random, &p);
                        (Some(p), b)
                    }
                    None => (None, 0),
                };
                let want = lines.next().expect("the golden has a line for every roll");
                let got = format!("ench {id} {offer} {bonus} {}", text(&picked));
                assert_eq!(got.trim_end(), want.trim_end(), "{name} offer {offer} roll {i}");
                n += 1;
            }
        }
    }
    assert!(lines.next().is_none());
    assert_eq!(n, 7000);
}

#[test]
fn cost_table_1_to_30() {
    let cfg = EnchConfig::default();
    let got: Vec<i32> = (1..=30).map(|l| table_cost(&cfg, l)).collect();
    assert_eq!(got, [1, 1, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 5, 5, 5, 6, 6, 6, 7, 7, 7, 8, 8, 8, 8, 9, 9, 9, 10, 10]);
    for (l, want) in [(1, 1), (5, 2), (10, 4), (15, 5), (20, 7), (25, 8), (30, 10)] {
        assert_eq!(table_cost(&cfg, l), want, "spec example {l}");
    }
    assert_eq!(table_cost(&cfg, 0), 1);
    assert_eq!(table_cost(&cfg, -7), 1);
    assert_eq!(table_cost(&cfg, 31), 10);
    assert_eq!(table_cost(&cfg, i32::MAX), 10);
    // the integer form equals the float formula for every offer
    for l in 1..=30i32 {
        assert_eq!(table_cost(&cfg, l), (1.0 + 9.0 * f64::from(l - 1) / 29.0 + 0.5).floor() as i32, "L = {l}");
    }
    // other configs stay monotone and inside their range
    let c = EnchConfig { table_cost_min: 2, table_cost_max: 7, table_cost_offer_cap: 12, ..EnchConfig::default() };
    let v: Vec<i32> = (1..=14).map(|l| table_cost(&c, l)).collect();
    assert_eq!((v[0], v[11], v[13]), (2, 7, 7));
    assert!(v.windows(2).all(|w| w[0] <= w[1]));
}

#[test]
fn lapis_is_by_position_and_books_are_refused() {
    let cfg = EnchConfig::default();
    assert_eq!([0, 1, 2].map(|o| lapis_cost(&cfg, o)), [1, 2, 3]);
    let pick = ItemStack::new(278, 1, 0);
    assert!(table_accepts(&cfg, &pick));
    assert!(!table_accepts(&cfg, &ItemStack::new(340, 1, 0)), "a book gets no offers");
    assert!(!table_accepts(&cfg, &ItemStack::new(403, 1, 0)), "an enchanted book never");
    assert!(!table_accepts(&cfg, &ItemStack::new(1, 1, 0)), "stone");
    let mut enchanted = ItemStack::new(278, 1, 0);
    enchant::add_enchantment(&mut enchanted, 34, 1);
    assert!(!table_accepts(&cfg, &enchanted), "already enchanted");
    let books = EnchConfig { table_books: true, ..EnchConfig::default() };
    assert!(table_accepts(&books, &ItemStack::new(340, 1, 0)), "table.books=true: vanilla");
    assert!(!table_accepts(&books, &ItemStack::new(340, 2, 0)), "a stack of two books is not enchantable");
}

#[test]
fn quality_and_beta_follow_the_design() {
    let cfg = EnchConfig::default();
    let q = |v: &[(i32, i32)]| quality(&cfg, &v.iter().map(|&(i, l)| e(i, l)).collect::<Vec<_>>());
    let near = |a: f64, b: f64| (a - b).abs() < 1e-12;
    assert!(near(q(&[(32, 3)]), 0.36), "Efficiency III alone");
    assert!(near(q(&[(32, 4)]), 0.64), "Efficiency IV alone");
    assert!(near(q(&[(33, 1)]), 0.9), "Silk Touch alone");
    assert!(near(q(&[(34, 3)]), 1.0) && near(q(&[(35, 3)]), 1.0));
    assert!(near(q(&[(32, 4), (34, 3)]), 1.64));
    assert_eq!(q(&[]), 0.0);
    // beta: 0 up to the start level, betaMax from the full level, t^2 between
    assert_eq!(beta(&cfg, 1), 0.0);
    assert_eq!(beta(&cfg, 8), 0.0);
    assert_eq!(beta(&cfg, 30), 2.0);
    assert_eq!(beta(&cfg, 99), 2.0);
    assert_eq!(beta(&cfg, 19), 2.0 * (11.0f64 / 22.0) * (11.0 / 22.0));
    let b: Vec<f64> = (1..=40).map(|l| beta(&cfg, l)).collect();
    assert!(b.windows(2).all(|w| w[0] <= w[1]));
}

fn tally(cfg: &EnchConfig, item: i32, offer: i32, n: usize, seed: i64, vanilla: bool) -> BTreeMap<Vec<(i32, i32)>, usize> {
    let random = JavaRandom::new(seed);
    let mut m = BTreeMap::new();
    for _ in 0..n {
        let r = if vanilla { enchant::enchantment_entries(&random, item, offer) } else { generate(cfg, &random, item, offer) };
        *m.entry(r.map(|v| key(&v)).unwrap_or_default()).or_insert(0) += 1;
    }
    m
}

#[test]
fn k1_is_the_vanilla_generator_draw_for_draw() {
    // vanilla's table: one candidate and no modern extras (table.unbreaking-any defaults on since 2026-11-10)
    let cfg = EnchConfig { bias_candidates: 1, table_unbreaking_any: false, ..EnchConfig::default() };
    for (_, id) in ITEMS {
        for offer in [1, 8, 15, 30, 45] {
            let (a, b) = (JavaRandom::new(7 + i64::from(id)), JavaRandom::new(7 + i64::from(id)));
            for _ in 0..300 {
                assert_eq!(generate(&cfg, &a, id, offer), enchant::enchantment_entries(&b, id, offer));
            }
            assert_eq!(a.next_int_bounded(1 << 30), b.next_int_bounded(1 << 30), "same draws: item {id}, offer {offer}");
        }
    }
}

#[test]
fn k3_draws_three_vanilla_outcomes_then_one_selection() {
    // beta = 0 at offer <= 8: the three vanilla outcomes in order, then nextInt(3 * 1024) (every weight is 1024)
    let cfg = EnchConfig::default();
    let (a, b) = (JavaRandom::new(99), JavaRandom::new(99));
    for _ in 0..200 {
        let got = generate(&cfg, &a, 278, 8);
        let c: Vec<_> = (0..3).map(|_| enchant::enchantment_entries(&b, 278, 8)).collect();
        let live = c.iter().filter(|x| x.is_some()).count() as i32;
        if live == 0 {
            assert!(got.is_none());
            continue;
        }
        let mut r = b.next_int_bounded(1024 * live);
        let mut want = None;
        for x in c.into_iter().flatten() {
            r -= 1024;
            if r < 0 {
                want = Some(x);
                break;
            }
        }
        assert_eq!(got, want);
    }
    assert_eq!(a.next_int_bounded(1 << 30), b.next_int_bounded(1 << 30));
}

#[test]
fn nothing_enchantable_is_none_and_costs_only_the_candidate_draws() {
    // a flint and steel (259) has no table class: every candidate is None, no selection draw
    let cfg = EnchConfig::default();
    let (a, b) = (JavaRandom::new(5), JavaRandom::new(5));
    assert_eq!(generate(&cfg, &a, 259, 30), None);
    for _ in 0..3 {
        let _ = enchant::enchantment_entries(&b, 259, 30);
    }
    assert_eq!(a.next_int_bounded(1 << 30), b.next_int_bounded(1 << 30));
}

#[test]
fn level_30_diamond_pickaxe_matches_the_design_distribution() {
    let cfg = EnchConfig::default();
    let n = 40_000;
    let m = tally(&cfg, 278, 30, n, 164, false);
    let share = |k: &[(i32, i32)]| m.get(k).copied().unwrap_or(0) as f64 / n as f64;
    assert!(share(&[(32, 3)]) < 0.02, "Efficiency III only: {}", share(&[(32, 3)]));
    let singles = m.iter().filter(|(k, _)| k.len() == 1).map(|(_, v)| *v).sum::<usize>() as f64 / n as f64;
    assert!((0.05..0.20).contains(&singles), "singles {singles}");
    // the design's table: Eff III only 0.51 %, singles 10.3 %, Eff IV + Unb III the most frequent outcome (22.4 %)
    assert!((0.002..0.010).contains(&share(&[(32, 3)])));
    assert!((0.085..0.125).contains(&singles));
    let top = m.iter().max_by_key(|(_, v)| **v).unwrap();
    assert_eq!(top.0, &vec![(32, 4), (34, 3)]);
    // vanilla for contrast: Eff III only is 3.29 %
    let v = tally(&cfg, 278, 30, n, 164, true);
    assert!(*v.get(&vec![(32, 3)]).unwrap() as f64 / n as f64 > 0.025);
}

#[test]
fn beta_zero_has_the_vanilla_law() {
    // beta = 0 -> a uniform pick among i.i.d. vanilla outcomes: the law is vanilla's (different draws, same distribution)
    // compares with the vanilla table, which has no table.unbreaking-any (its default is on): off here
    let cfg = EnchConfig { bias_beta_max: 0.0, table_unbreaking_any: false, ..EnchConfig::default() };
    let n = 60_000usize;
    for (item, offer) in [(278, 30), (276, 30), (311, 30), (261, 15)] {
        let ext = tally(&cfg, item, offer, n, 31, false);
        let van = tally(&cfg, item, offer, n, 77, true);
        let mut compared = 0;
        for (k, &c) in &van {
            let p1 = c as f64 / n as f64;
            if p1 < 0.01 {
                continue;
            }
            let p2 = ext.get(k).copied().unwrap_or(0) as f64 / n as f64;
            let sigma = (p1 * (1.0 - p1) / n as f64 * 2.0).sqrt();
            assert!((p1 - p2).abs() < 3.5 * sigma, "item {item} offer {offer} outcome {k:?}: vanilla {p1} vs {p2} (sigma {sigma})");
            compared += 1;
        }
        assert!(compared >= 3);
    }
}

#[test]
fn bonus_odds_over_a_million_rolls() {
    let cfg = EnchConfig::default();
    let random = JavaRandom::new(164);
    let unbreaking_iii = [e(34, 3)];
    let mut got = [0u32; 3];
    for _ in 0..1_000_000 {
        let (out, b) = bonus_roll(&cfg, &random, &unbreaking_iii);
        assert_eq!(out[0].level, 3 + i32::from(b));
        got[b as usize] += 1;
    }
    // configured 98.9 / 1.0 / 0.1 %, binomial sigma at n = 1e6: 0.0099 % / 0.0099 % / 0.0032 %
    let pct = |c: u32| f64::from(c) / 10_000.0;
    assert!((pct(got[0]) - 98.9).abs() < 0.04, "none {}", pct(got[0]));
    assert!((pct(got[1]) - 1.0).abs() < 0.04, "+1 {}", pct(got[1]));
    assert!((pct(got[2]) - 0.1).abs() < 0.015, "+2 {}", pct(got[2]));
}

#[test]
fn bonus_draw_order() {
    let cfg = EnchConfig::default();
    let fresh = |s| JavaRandom::new(s);
    // nothing eligible at its vanilla maximum (Eff IV, Fortune III is not on the list): no draw at all
    let (a, b) = (fresh(3), fresh(3));
    let none = [e(32, 4), e(35, 3), e(33, 1)];
    assert_eq!(bonus_roll(&cfg, &a, &none), (none.to_vec(), 0));
    assert_eq!(a.next_int_bounded(1 << 30), b.next_int_bounded(1 << 30));
    // one eligible, no bonus rolled: exactly one nextInt(10000); with a bonus: still one (no pick draw)
    let one = [e(32, 5), e(35, 3)];
    for seed in 0..2000 {
        let (a, b) = (fresh(seed), fresh(seed));
        let r = b.next_int_bounded(10_000);
        let (out, bonus) = bonus_roll(&cfg, &a, &one);
        assert_eq!(bonus, if r < 10 { 2 } else if r < 110 { 1 } else { 0 }, "seed {seed}");
        assert_eq!(out[0].level, 5 + i32::from(bonus));
        assert_eq!(out[1], e(35, 3), "only an eligible entry rises");
        assert_eq!(a.next_int_bounded(1 << 30), b.next_int_bounded(1 << 30));
    }
    // several eligible: a bonus draws nextInt(count) for which entry (pick order), nothing else does
    let two = [e(0, 4), e(34, 3), e(2, 4)];
    let mut hit = [0; 3];
    for seed in 0..40_000 {
        let (a, b) = (fresh(seed), fresh(seed));
        let r = b.next_int_bounded(10_000);
        let (out, bonus) = bonus_roll(&cfg, &a, &two);
        if r >= 110 {
            assert_eq!(bonus, 0);
            assert_eq!(out, two.to_vec());
        } else {
            let which = b.next_int_bounded(3) as usize;
            assert_eq!(bonus, if r < 10 { 2 } else { 1 });
            for (i, (o, w)) in out.iter().zip(two).enumerate() {
                assert_eq!(o.level, w.level + if i == which { i32::from(bonus) } else { 0 });
            }
            hit[which] += 1;
        }
        assert_eq!(a.next_int_bounded(1 << 30), b.next_int_bounded(1 << 30));
    }
    assert!(hit.iter().all(|&h| h > 80), "every entry gets picked: {hit:?}");
    // config: eligibility and odds are read from the config
    let off = EnchConfig { bonus_eligible: [false; 22], ..EnchConfig::default() };
    let a = fresh(1);
    assert_eq!(bonus_roll(&off, &a, &one).1, 0);
    let always = EnchConfig { bonus_plus1: 0, bonus_plus2: 10_000, ..EnchConfig::default() };
    assert_eq!(bonus_roll(&always, &fresh(1), &one).0[0].level, 7);
}

#[test]
fn unbreaking_rolls_at_the_table_on_non_tools_by_default() {
    // table.unbreaking-any defaults on: a sword, a chestplate and a bow can all get Unbreaking (34) from the table.
    // With the option off (the 1.6.4 table) none of them can.
    let on = EnchConfig::default();
    assert!(on.table_unbreaking_any);
    let off = EnchConfig { table_unbreaking_any: false, ..EnchConfig::default() };
    for (name, id) in [("diamond_sword", 276), ("diamond_chestplate", 311), ("bow", 261)] {
        let mut seen_on = false;
        let mut seen_off = false;
        for offer in [5, 15, 22, 30] {
            let random = JavaRandom::new(7 * 1000 + i64::from(id) * 31 + i64::from(offer));
            for _ in 0..400 {
                if generate(&on, &random, id, offer).iter().flatten().any(|x| x.id == 34) {
                    seen_on = true;
                }
                if generate(&off, &random, id, offer).iter().flatten().any(|x| x.id == 34) {
                    seen_off = true;
                }
            }
        }
        assert!(seen_on, "{name}: Unbreaking should roll at the table with the default");
        assert!(!seen_off, "{name}: Unbreaking must not roll at the table with table.unbreaking-any=false");
    }
}
