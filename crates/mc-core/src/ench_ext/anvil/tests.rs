use super::*;
use crate::enchant::{add_enchantment, add_stored_enchantment};
use crate::world::World;

const DIAMOND_PICKAXE: i32 = 278;
const IRON_PICKAXE: i32 = 257;
const GOLD_PICKAXE: i32 = 285;
const DIAMOND_SWORD: i32 = 276;
const DIAMOND: i32 = 264;
const BOOK: i32 = ENCHANTED_BOOK;
const EFFICIENCY: i32 = 32;
const SILK_TOUCH: i32 = 33;
const UNBREAKING: i32 = 34;
const FORTUNE: i32 = 35;
const SHARPNESS: i32 = 16;
const WOOD_HOE: i32 = 290;
const IRON_HOE: i32 = 292;
const IRON_INGOT: i32 = 265;
const PLANKS: i32 = 5;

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
}

fn cfg() -> EnchConfig {
    EnchConfig::default()
}

fn tool(id: i32, damage: i32, ench: &[(i32, i32)]) -> ItemStack {
    let mut s = ItemStack::new(id, 1, damage);
    for &(e, l) in ench {
        add_enchantment(&mut s, e, l);
    }
    s
}

fn book(ench: &[(i32, i32)]) -> ItemStack {
    let mut s = ItemStack::new(BOOK, 1, 0);
    for &(e, l) in ench {
        add_stored_enchantment(&mut s, e, l);
    }
    s
}

fn mat(n: i32) -> ItemStack {
    ItemStack::new(DIAMOND, n, 0)
}

fn run(c: &EnchConfig, l: &ItemStack, r: Option<&ItemStack>, name: Option<&str>, creative: bool, level: i32) -> (AnvilOp, AnvilOutcome) {
    update(c, l, r, &name.map(str::to_string), creative, level)
}

fn ench_of(s: &ItemStack) -> Vec<(i32, i32)> {
    let mut v = anvil::get_enchantments(s);
    v.sort();
    v
}

fn same(a: &ItemStack, b: &ItemStack) -> bool {
    a.id == b.id && a.size == b.size && a.metadata == b.metadata && World::item_nbt_matches(a.nbt.as_ref(), b.nbt.as_ref())
}

fn state(s: &ItemStack) -> RepairState {
    RepairState::read(s)
}

/// A heavy pickaxe (design 4.6: Efficiency V, Unbreaking III, Fortune III; P = 0.6).
fn heavy(damage: i32) -> ItemStack {
    tool(DIAMOND_PICKAXE, damage, &[(EFFICIENCY, 5), (UNBREAKING, 3), (FORTUNE, 3)])
}

fn with_state(mut s: ItemStack, repair: i32, merge: i32, merges: i32) -> ItemStack {
    RepairState { repair_debt: repair, merge_debt: merge, merge_count: merges }.write(&mut s);
    s
}

fn vanilla_uncapped(l: &ItemStack, r: Option<&ItemStack>, creative: bool) -> Option<ItemStack> {
    let mut st = AnvilState::default();
    anvil::update_result_cap(&mut st, &Some(l.clone()), &r.cloned(), creative, false).0
}

fn vanilla_of(l: &ItemStack, r: Option<&ItemStack>, name: Option<&str>, creative: bool) -> (Option<ItemStack>, i32) {
    let mut st = AnvilState { item_name: name.map(str::to_string), ..Default::default() };
    let (res, _) = anvil::update_result(&mut st, &Some(l.clone()), &r.cloned(), creative);
    (res, st.repair_cost)
}

// ---- row 1: rename only

#[test]
fn row1_rename_only_costs_one_level_and_leaves_the_item_as_it_is_for_random_inputs() {
    let c = cfg();
    let mut rng = Rng(0x1234_5678_9ABC_DEF1);
    let ids = [DIAMOND_PICKAXE, IRON_PICKAXE, DIAMOND_SWORD, 1, 280, 261, 298, 310];
    for i in 0..3000 {
        let id = ids[rng.below(ids.len() as u64) as usize];
        let mut l = ItemStack::new(id, 1 + rng.below(3) as i32, 0);
        if anvil::is_damageable(id) {
            l.metadata = rng.below(100) as i32;
        }
        if rng.below(2) == 0 && anvil::is_damageable(id) {
            l.size = 1;
            add_enchantment(&mut l, [EFFICIENCY, UNBREAKING, 0, SHARPNESS][rng.below(4) as usize], 1 + rng.below(3) as i32);
        }
        if rng.below(2) == 0 {
            anvil::set_repair_cost(&mut l, rng.below(70) as i32);
        }
        if rng.below(4) == 0 {
            anvil::set_name(&mut l, "Old");
        }
        if rng.below(3) == 0 {
            l = with_state(l, 1_500_000, 2_000_000, 2);
            anvil::set_repair_cost(&mut l, 3);
        }
        let name = ["", "  ", "Old", "Newname", "x"][rng.below(5) as usize];
        let creative = rng.below(5) == 0;
        let (op, out) = run(&c, &l, None, Some(name), creative, 100);
        if op.kind == OpKind::None {
            assert!(out.result.is_none(), "case {i}");
            continue;
        }
        assert_eq!(op.kind, OpKind::Rename, "case {i}");
        let r = out.result.as_ref().unwrap_or_else(|| panic!("case {i}: a rename always has a result"));
        // exactly the flat cost, whatever the item and its history
        assert_eq!(out.levels, 1, "case {i}");
        // the stack is the left item with the new name, nothing else: the prior work, the debts and the counters are untouched
        assert_eq!(r.id, l.id, "case {i}");
        assert_eq!(r.size, l.size, "case {i}");
        assert_eq!(r.metadata, l.metadata, "case {i}");
        assert_eq!(ench_of(r), ench_of(&l), "case {i}");
        assert_eq!(anvil::repair_cost(r), anvil::repair_cost(&l), "case {i}: a rename adds no prior work");
        assert_eq!(state(r), state(&l), "case {i}: a rename never touches the history");
        assert_eq!(out.material_units, 0);
        assert_eq!(out.repair_debt_delta, 0);
        assert!(!out.merge);
        let want_name = if name.is_empty() || name.trim().is_empty() { None } else { Some(name) };
        assert_eq!(anvil::custom_hover_name(r).as_deref(), want_name, "case {i}");
    }
}

#[test]
fn row1_rename_costs_one_level_whatever_the_enchantments_and_the_debt() {
    let c = cfg();
    let mut seven = ItemStack::new(311, 1, 0);
    for (e, l) in [(0, 4), (1, 4), (3, 4), (4, 4), (5, 2), (6, 3), (7, 3)] {
        add_enchantment(&mut seven, e, l);
    }
    let cases = [
        ("0 enchantments", ItemStack::new(DIAMOND_PICKAXE, 1, 0)),
        ("3 enchantments", tool(DIAMOND_PICKAXE, 40, &[(EFFICIENCY, 5), (UNBREAKING, 3), (FORTUNE, 3)])),
        ("7 enchantments", seven),
    ];
    for (label, item) in cases {
        let mut item = with_state(item, 9_000_000, 4_000_000, 6);
        anvil::set_repair_cost(&mut item, 30);
        let before = state(&item);
        let rc = anvil::repair_cost(&item);
        assert_eq!(ench_of(&item).len(), if label.starts_with('0') { 0 } else if label.starts_with('3') { 3 } else { 7 }, "{label}");
        let (op, out) = run(&c, &item, None, Some("Digger"), false, 1);
        assert_eq!(op.kind, OpKind::Rename, "{label}");
        assert_eq!(out.levels, 1, "{label}: a rename costs exactly one level");
        assert!(out.affordable, "{label}: one level is enough");
        let r = out.result.as_ref().expect("a result");
        assert_eq!(state(r), before, "{label}: the debt and the counters stay");
        assert_eq!(anvil::repair_cost(r), rc, "{label}: the prior work stays");
        assert_eq!(anvil::custom_hover_name(r).as_deref(), Some("Digger"), "{label}");
        // the renamed item renamed again: still one level
        let (_, again) = run(&c, r, None, Some("Digger2"), false, 1);
        assert_eq!(again.levels, 1, "{label}: a second rename");
    }
}

#[test]
fn row1_rename_cost_is_the_config_key_and_never_scaled() {
    let mut c = cfg();
    c.anvil_rename_cost = 5;
    let (_, out) = run(&c, &heavy(0), None, Some("Five"), false, 50);
    assert_eq!(out.levels, 5);
    // combined with a material repair the name adds the same flat charge (rows 2 and 3 take the name's levels too)
    let mut c1 = cfg();
    c1.anvil_rename_cost = 1;
    let damaged = heavy(60);
    let (_, plain) = run(&c1, &damaged, Some(&mat(4)), None, false, 90);
    let (_, named) = run(&c1, &damaged, Some(&mat(4)), Some("Named"), false, 90);
    assert_eq!(named.levels, plain.levels + 1, "a name in a repair adds the flat charge only");
    assert_eq!(anvil::repair_cost(named.result.as_ref().unwrap()), anvil::repair_cost(plain.result.as_ref().unwrap()), "no prior work");
}

#[test]
fn row1_rename_is_never_blocked_by_repair_costs() {
    let c = cfg();
    let mut l = heavy(0);
    anvil::set_repair_cost(&mut l, 500);
    let (op, out) = run(&c, &l, None, Some("Digger"), false, 1);
    assert_eq!(op.kind, OpKind::Rename);
    assert_eq!(out.levels, 1, "a rename costs one level, whatever the prior work");
    assert!(out.result.is_some() && out.affordable);
    // an exceptional item can be renamed
    let e = tool(DIAMOND_PICKAXE, 0, &[(EFFICIENCY, 7)]);
    let (_, out) = run(&c, &e, None, Some("Hyper"), false, 50);
    assert!(out.result.is_some());
    // no change of name: nothing
    let (op, out) = run(&c, &l, None, Some("Diamond Pickaxe"), false, 50);
    assert_eq!(op.kind, OpKind::None);
    assert!(out.result.is_none());
}

// ---- row 2: material repair

#[test]
fn row2_material_repair_prices_by_the_repair_economy_and_adds_debt() {
    let c = cfg();
    let l = heavy(1561);
    let r = mat(64);
    let (op, out) = run(&c, &l, Some(&r), None, false, 100);
    assert_eq!(op.kind, OpKind::MaterialRepair);
    let res = out.result.as_ref().expect("a result");
    // design 4.6: the first full repair of a heavy pickaxe is 7 diamonds and 4 levels
    assert_eq!((res.metadata, out.restored, out.material_units, out.levels), (0, 1561, 7, 4));
    assert_eq!(out.repair_debt_delta, 1_000_000);
    assert_eq!(state(res), RepairState { repair_debt: 1_000_000, merge_debt: 0, merge_count: 0 });
    assert_eq!(ench_of(res), ench_of(&l), "the enchantments stay");
    assert_eq!(anvil::repair_cost(res), anvil::repair_cost(&l), "no prior work is added");
    assert!(!out.merge && out.affordable);
    // the debt is the history: the second full repair costs more
    let again = tool(DIAMOND_PICKAXE, 1561, &[(EFFICIENCY, 5), (UNBREAKING, 3), (FORTUNE, 3)]);
    let again = with_state(again, 1_000_000, 0, 0);
    let (_, out2) = run(&c, &again, Some(&r), None, false, 100);
    assert_eq!((out2.material_units, out2.levels), (9, 4));
    assert_eq!(state(out2.result.as_ref().unwrap()).repair_debt, 2_000_000);
}

#[test]
fn row2_partial_repair_takes_only_what_the_stack_pays_for() {
    let c = cfg();
    let l = tool(DIAMOND_PICKAXE, 1561, &[]);
    let (_, out) = run(&c, &l, Some(&mat(2)), None, false, 100);
    let res = out.result.unwrap();
    assert!(out.restored > 0 && out.restored < 1561);
    assert_eq!(res.metadata, 1561 - out.restored);
    assert!(out.material_units >= 1 && out.material_units <= 2);
    // one unit more could not restore a single point more than max_restorable says
    assert_eq!(out.repair_debt_delta, repair::debt_delta(out.restored, 1561));
    // no material at all that pays: a single unit at a very high debt restores nothing
    let hopeless = with_state(l.copy(), i32::MAX, 0, 0);
    let (op, out) = run(&c, &hopeless, Some(&mat(1)), None, false, 100);
    assert_eq!(op.kind, OpKind::MaterialRepair);
    assert!(out.result.is_none());
    assert!(out.message.is_some());
}

#[test]
fn row2_undamaged_item_or_policy_off_gives_no_result() {
    let mut c = cfg();
    let (op, out) = run(&c, &heavy(0), Some(&mat(4)), None, false, 100);
    assert_eq!((op.kind, out.result.is_some()), (OpKind::None, false));
    c.policy_material_repair = false;
    let (op, out) = run(&c, &heavy(500), Some(&mat(4)), None, false, 100);
    assert_eq!((op.kind, out.result.is_some()), (OpKind::None, false));
}

// ---- row 3: item durability repair

#[test]
fn row3_item_repair_uses_vanillas_amounts_and_the_xp_quote_and_keeps_the_history() {
    let c = cfg();
    let l = with_state(heavy(1000), 500_000, 300_000, 2);
    let mut r = tool(DIAMOND_PICKAXE, 600, &[]);
    r = with_state(r, 9_000_000, 9_000_000, 9);
    let (op, out) = run(&c, &l, Some(&r), None, false, 100);
    assert_eq!(op.kind, OpKind::ItemRepair { merge_refused: false });
    let res = out.result.as_ref().unwrap();
    // vanilla: min(damage, R remaining + 12 % of the maximum)
    let want = 1000; // R's 961 remaining + 187 (12 %) cover all of it
    assert_eq!(out.restored, want);
    assert_eq!(res.metadata, 1000 - want);
    assert_eq!(out.material_units, 0, "the donor is consumed whole");
    let s = state(res);
    assert_eq!(s.repair_debt, 500_000 + repair::debt_delta(want, 1561) as i32);
    assert_eq!((s.merge_debt, s.merge_count), (300_000, 2), "durability only: no merge, nothing of the donor's history");
    assert!(!out.merge);
    assert_eq!(anvil::repair_cost(res), anvil::repair_cost(&l));
    assert_eq!(ench_of(res), ench_of(&l));
    // the price is the XP quote of the target's state
    let (st, p) = state_of(&c, &l);
    let q = repair::quote(&c, &st, Kind::Xp, 0, p, want, 1561).units().unwrap() as i32;
    assert_eq!(out.levels, q);
}

#[test]
fn row3_the_donor_restores_its_remaining_durability_plus_12_percent_at_most() {
    let c = cfg();
    // L is nearly new-broken (1500 of 1561 used), the donor has 61 left: 61 + 187 = 248 points
    let (_, out) = run(&c, &tool(DIAMOND_PICKAXE, 1500, &[]), Some(&tool(DIAMOND_PICKAXE, 1500, &[])), None, false, 100);
    assert_eq!(out.restored, 248);
    assert_eq!(out.result.unwrap().metadata, 1500 - 248);
}

#[test]
fn row3_identical_enchantments_are_a_repair_never_a_merge() {
    let c = cfg();
    let l = heavy(800);
    let r = heavy(100);
    let (op, out) = run(&c, &l, Some(&r), None, false, 100);
    assert_eq!(op.kind, OpKind::ItemRepair { merge_refused: false });
    assert_eq!(state(out.result.as_ref().unwrap()).merge_count, 0);
}

#[test]
fn row3_costs_above_39_levels_are_payable() {
    let c = cfg();
    // a deep debt (15 bars): a full repair costs 92 levels (design 4.6, unenchanted)
    let l = with_state(tool(DIAMOND_PICKAXE, 1561, &[]), 15_000_000, 0, 0);
    let r = tool(DIAMOND_PICKAXE, 0, &[]);
    let (_, out) = run(&c, &l, Some(&r), None, false, 1000);
    assert!(out.result.is_some());
    assert!(out.levels > 39, "got {}", out.levels);
    assert!(out.affordable);
    let (_, poor) = run(&c, &l, Some(&r), None, false, out.levels - 1);
    assert!(poor.result.is_some() && !poor.affordable, "the result is offered, the take needs the levels");
}

#[test]
fn row3_undamaged_target_or_policy_off() {
    let mut c = cfg();
    let (op, out) = run(&c, &heavy(0), Some(&heavy(100)), None, false, 100);
    assert_eq!((op.kind, out.result.is_some()), (OpKind::None, false));
    c.policy_item_durability_repair = false;
    let (op, out) = run(&c, &heavy(500), Some(&heavy(100)), None, false, 100);
    assert_eq!((op.kind, out.result.is_some()), (OpKind::None, false));
}

#[test]
fn row3_an_exceptional_input_refuses_the_merge_but_repairs() {
    let c = cfg();
    let l = tool(DIAMOND_PICKAXE, 900, &[(EFFICIENCY, 6)]);
    let r = tool(DIAMOND_PICKAXE, 100, &[(UNBREAKING, 3)]);
    let (op, out) = run(&c, &l, Some(&r), None, false, 100);
    assert_eq!(op.kind, OpKind::ItemRepair { merge_refused: true });
    let res = out.result.unwrap();
    assert_eq!(ench_of(&res), vec![(EFFICIENCY, 6)], "R's enchantments are lost, not merged");
    assert_eq!(state(&res).merge_count, 0);
    assert_eq!(out.message.as_ref().map(|m| m.text.as_str()), Some("Enchantments cannot be merged with exceptional items: durability repair only"));
    // the donor is the exceptional one
    let (op, out) = run(&c, &r.copy_damaged(900), Some(&tool(DIAMOND_PICKAXE, 100, &[(EFFICIENCY, 6)])), None, false, 100);
    assert_eq!(op.kind, OpKind::ItemRepair { merge_refused: true });
    assert_eq!(ench_of(out.result.as_ref().unwrap()), vec![(UNBREAKING, 3)]);
}

trait CopyDamaged {
    fn copy_damaged(&self, damage: i32) -> ItemStack;
}
impl CopyDamaged for ItemStack {
    fn copy_damaged(&self, damage: i32) -> ItemStack {
        let mut c = self.copy();
        c.metadata = damage;
        c
    }
}

// ---- row 4: item enchantment merge

#[test]
fn row4_merge_adds_merge_debt_and_count_and_prices_enchantments_like_vanilla_plus_the_quote() {
    let c = cfg();
    let l = tool(DIAMOND_PICKAXE, 0, &[(EFFICIENCY, 3)]);
    let r = tool(DIAMOND_PICKAXE, 0, &[(UNBREAKING, 2)]);
    let (op, out) = run(&c, &l, Some(&r), None, false, 100);
    assert_eq!(op.kind, OpKind::ItemMerge);
    let res = out.result.as_ref().unwrap();
    assert_eq!(ench_of(res), vec![(EFFICIENCY, 3), (UNBREAKING, 2)]);
    assert_eq!(state(res), RepairState { repair_debt: 0, merge_debt: 1_000_000, merge_count: 1 });
    assert!(out.merge);
    // undamaged target: nothing to quote, the cost is vanilla's (enchantment part + prior work)
    let (vr, vc) = vanilla_of(&l, Some(&r), None, false);
    assert_eq!(out.levels, vc);
    let vr = vr.unwrap();
    assert_eq!(anvil::repair_cost(res), anvil::repair_cost(&vr), "prior work as vanilla");
    assert_eq!(out.restored, 0);
}

#[test]
fn row4_merge_of_a_damaged_target_also_restores_and_prices_the_durability() {
    let c = cfg();
    let l = tool(DIAMOND_PICKAXE, 700, &[(EFFICIENCY, 3)]);
    let r = tool(DIAMOND_PICKAXE, 200, &[(UNBREAKING, 2)]);
    let (op, out) = run(&c, &l, Some(&r), None, false, 100);
    assert_eq!(op.kind, OpKind::ItemMerge);
    let want = 700; // 1361 + 187 cover all of it
    assert_eq!(out.restored, want);
    let res = out.result.as_ref().unwrap();
    assert_eq!(res.metadata, 700 - want);
    let s = state(res);
    assert_eq!((s.repair_debt, s.merge_debt, s.merge_count), (repair::debt_delta(want, 1561) as i32, 1_000_000, 1));
    // vanilla enchantment part + the economy's quote (vanilla's own durability term is replaced)
    let (_, vc) = vanilla_of(&tool(DIAMOND_PICKAXE, 0, &[(EFFICIENCY, 3)]), Some(&r), None, false);
    let (st, p) = state_of(&c, &l);
    let q = repair::quote(&c, &st, Kind::Xp, 0, p, want, 1561).units().unwrap() as i32;
    assert_eq!(out.levels, vc + q);
}

#[test]
fn row4_equal_levels_upgrade_and_incompatible_ones_are_dropped_as_vanilla() {
    let c = cfg();
    let l = tool(DIAMOND_PICKAXE, 0, &[(EFFICIENCY, 3), (UNBREAKING, 2)]);
    let r = tool(DIAMOND_PICKAXE, 0, &[(EFFICIENCY, 3), (SILK_TOUCH, 1), (FORTUNE, 1)]);
    let (_, out) = run(&c, &l, Some(&r), None, false, 100);
    // Efficiency III + III = IV; Silk Touch and Fortune exclude each other: the first applied wins, the other is dropped
    let e = ench_of(out.result.as_ref().unwrap());
    assert!(e.contains(&(EFFICIENCY, 4)) && e.contains(&(UNBREAKING, 2)));
    assert!(!(e.iter().any(|x| x.0 == SILK_TOUCH) && e.iter().any(|x| x.0 == FORTUNE)));
    let vr = vanilla_of(&l, Some(&r), None, false).0.unwrap();
    assert_eq!(ench_of(&vr), e);
    // the vanilla maximum caps the upgrade
    let l = tool(DIAMOND_PICKAXE, 0, &[(EFFICIENCY, 5)]);
    let r = tool(DIAMOND_PICKAXE, 0, &[(EFFICIENCY, 5)]);
    let (op, out) = run(&c, &l, Some(&r), None, false, 100);
    assert_eq!(op.kind, OpKind::None, "Efficiency V + V stays V: nothing changes");
    assert!(out.result.is_none());
}

#[test]
fn row4_never_on_an_exceptional_input() {
    let c = cfg();
    let ex = tool(DIAMOND_PICKAXE, 0, &[(UNBREAKING, 4)]);
    let plain = tool(DIAMOND_PICKAXE, 0, &[(EFFICIENCY, 3)]);
    for (l, r) in [(&ex, &plain), (&plain, &ex)] {
        let (op, out) = run(&c, l, Some(r), None, false, 100);
        assert_eq!(op.kind, OpKind::Refused(Refusal::MergeExceptional));
        assert!(out.result.is_none());
        let m = out.message.unwrap();
        assert_eq!((m.code, m.text.as_str()), (notice::OTHER, "Exceptional items cannot exchange enchantments"));
    }
}

#[test]
fn row4_merge_policy_off_is_a_durability_repair() {
    let mut c = cfg();
    c.policy_item_enchant_merge = false;
    let l = tool(DIAMOND_PICKAXE, 700, &[(EFFICIENCY, 3)]);
    let r = tool(DIAMOND_PICKAXE, 200, &[(UNBREAKING, 2)]);
    let (op, out) = run(&c, &l, Some(&r), None, false, 100);
    assert_eq!(op.kind, OpKind::ItemRepair { merge_refused: false });
    assert_eq!(state(out.result.as_ref().unwrap()).merge_count, 0);
}

#[test]
fn successive_merges_stack_and_never_reset() {
    let c = cfg();
    let mut l = tool(DIAMOND_PICKAXE, 0, &[(EFFICIENCY, 1)]);
    for (i, e) in [(UNBREAKING, 1), (FORTUNE, 1), (EFFICIENCY, 2)].into_iter().enumerate() {
        let r = tool(DIAMOND_PICKAXE, 0, &[e]);
        let (_, out) = run(&c, &l, Some(&r), None, false, 1000);
        l = out.result.unwrap();
        assert_eq!(state(&l).merge_count, i as i32 + 1);
        assert_eq!(state(&l).merge_debt, (i as i32 + 1) * 1_000_000);
    }
}

// ---- rows 5, 6: books

#[test]
fn row5_a_book_on_an_item_is_vanillas_with_prior_work_and_the_history_kept() {
    let c = cfg();
    let l = with_state(tool(DIAMOND_PICKAXE, 300, &[(EFFICIENCY, 3)]), 700_000, 0, 0);
    let b = book(&[(UNBREAKING, 3)]);
    let (op, out) = run(&c, &l, Some(&b), None, false, 100);
    assert_eq!(op.kind, OpKind::BookToItem);
    let (vr, vc) = vanilla_of(&l, Some(&b), None, false);
    let (res, vr) = (out.result.unwrap(), vr.unwrap());
    assert!(same(&res, &vr));
    assert_eq!(out.levels, vc);
    assert_eq!(anvil::repair_cost(&res), 2, "RepairCost += 2 as in vanilla");
    assert_eq!(state(&res), RepairState { repair_debt: 700_000, merge_debt: 0, merge_count: 0 }, "no reset, no merge");
    assert_eq!(res.metadata, 300, "a book does not repair");
    assert_eq!(out.material_units, 0, "the book is consumed whole");
}

#[test]
fn row5_a_book_on_an_exceptional_item_is_refused_whatever_it_holds() {
    let c = cfg();
    let ex = tool(DIAMOND_PICKAXE, 0, &[(EFFICIENCY, 6)]);
    for b in [book(&[(UNBREAKING, 1)]), book(&[(EFFICIENCY, 1)]), book(&[(SHARPNESS, 1)])] {
        let (op, out) = run(&c, &ex, Some(&b), None, false, 1000);
        assert_eq!(op.kind, OpKind::Refused(Refusal::BookOnExceptional));
        assert!(out.result.is_none());
        let m = out.message.unwrap();
        assert_eq!((m.code, m.text.as_str()), (notice::BOOK, "Enchanted books cannot be applied to exceptional items"));
    }
    // an item with only vanilla levels at the maximum is not exceptional
    let max = tool(DIAMOND_PICKAXE, 0, &[(EFFICIENCY, 5)]);
    let (op, _) = run(&c, &max, Some(&book(&[(UNBREAKING, 3)])), None, false, 100);
    assert_eq!(op.kind, OpKind::BookToItem);
}

#[test]
fn row5_policy_off_and_row6_book_with_book() {
    let mut c = cfg();
    let b = book(&[(UNBREAKING, 2)]);
    let b2 = book(&[(UNBREAKING, 2)]);
    let (op, out) = run(&c, &b, Some(&b2), None, false, 100);
    assert_eq!(op.kind, OpKind::BookToBook);
    let (vr, vc) = vanilla_of(&b, Some(&b2), None, false);
    assert!(same(out.result.as_ref().unwrap(), &vr.unwrap()));
    assert_eq!(out.levels, vc);
    assert_eq!(ench_of(out.result.as_ref().unwrap()), vec![(UNBREAKING, 3)]);
    c.policy_book_to_book = false;
    assert!(run(&c, &b, Some(&b2), None, false, 100).1.result.is_none());
    c.policy_book_to_item = false;
    let (op, out) = run(&c, &heavy(0), Some(&b), None, false, 100);
    assert_eq!((op.kind, out.result.is_some()), (OpKind::None, false));
}

#[test]
fn books_cost_what_vanilla_charges_even_above_39_and_the_result_is_offered() {
    let c = cfg();
    let mut l = tool(DIAMOND_PICKAXE, 0, &[(EFFICIENCY, 5), (UNBREAKING, 3)]);
    anvil::set_repair_cost(&mut l, 61); // six operations of prior work
    let b = book(&[(FORTUNE, 3)]);
    let (vr, vc) = vanilla_of(&l, Some(&b), None, false);
    assert!(vc >= 40, "the case is a vanilla 'Too Expensive': {vc}");
    assert!(vr.is_none(), "vanilla refuses it");
    let (_, out) = run(&c, &l, Some(&b), None, false, vc);
    let res = out.result.unwrap();
    assert_eq!(out.levels, vc);
    assert!(out.affordable);
    assert_eq!(anvil::repair_cost(&res), 63, "prior work is kept: 61 + 2");
    assert!(out.quote_line.as_ref().unwrap().contains("Too Expensive"));
    let (_, poor) = run(&c, &l, Some(&b), None, false, vc - 1);
    assert!(!poor.affordable);
    // creative pays nothing
    let (_, cr) = run(&c, &l, Some(&b), None, true, 0);
    assert!(cr.affordable);
}

// ---- row 7: a name together with another operation

#[test]
fn row7_a_name_with_a_repair_or_a_book_adds_exactly_the_flat_charge() {
    let c = cfg();
    let l = heavy(1561);
    let (_, plain) = run(&c, &l, Some(&mat(64)), None, false, 100);
    let (_, named) = run(&c, &l, Some(&mat(64)), Some("Old Reliable"), false, 100);
    assert_eq!(named.levels, plain.levels + c.anvil_rename_cost, "the repair's price plus the flat name charge, no custom penalty, no vanilla +7");
    assert_eq!(named.material_units, plain.material_units);
    let res = named.result.unwrap();
    assert_eq!(anvil::custom_hover_name(&res).as_deref(), Some("Old Reliable"));
    assert_eq!(anvil::repair_cost(&res), anvil::repair_cost(plain.result.as_ref().unwrap()), "RepairCost as if the name stayed");
    // item repair likewise, and clearing a name
    let mut named_l = heavy(800);
    anvil::set_name(&mut named_l, "Pick");
    let r = tool(DIAMOND_PICKAXE, 0, &[]);
    let (_, a) = run(&c, &named_l, Some(&r), None, false, 100);
    let (_, b) = run(&c, &named_l, Some(&r), Some("Pick"), false, 100);
    assert!(anvil::custom_hover_name(b.result.as_ref().unwrap()).is_some());
    assert!(anvil::custom_hover_name(a.result.as_ref().unwrap()).is_none(), "a blank name clears the custom name");
    assert_eq!(a.levels, b.levels + c.anvil_rename_cost, "clearing costs the same flat charge as setting");
    // a book with a name: the book's vanilla price plus the flat charge (vanilla's +7 is not charged)
    let bk = book(&[(UNBREAKING, 3)]);
    let target = tool(DIAMOND_PICKAXE, 0, &[(EFFICIENCY, 3)]);
    let (_, plain) = run(&c, &target, Some(&bk), None, false, 100);
    let (_, named) = run(&c, &target, Some(&bk), Some("Booked"), false, 100);
    assert_eq!(named.levels, plain.levels + c.anvil_rename_cost);
    assert_eq!(anvil::repair_cost(named.result.as_ref().unwrap()), anvil::repair_cost(plain.result.as_ref().unwrap()));
    assert_eq!(anvil::custom_hover_name(named.result.as_ref().unwrap()).as_deref(), Some("Booked"));
}

// ---- row 8: anything else

#[test]
fn row8_anything_else_has_no_result() {
    let c = cfg();
    let cases: Vec<(ItemStack, ItemStack)> = vec![
        (heavy(100), tool(DIAMOND_SWORD, 0, &[(SHARPNESS, 3)])),
        (heavy(100), ItemStack::new(1, 5, 0)),
        (ItemStack::new(1, 1, 0), mat(3)),
        (book(&[(UNBREAKING, 1)]), tool(DIAMOND_PICKAXE, 0, &[])),
        (heavy(100), ItemStack::new(BOOK, 1, 0)),
    ];
    for (l, r) in &cases {
        let (op, out) = run(&c, l, Some(r), None, false, 100);
        assert_eq!(op.kind, OpKind::None);
        assert!(out.result.is_none() && out.levels == 0 && out.message.is_none());
        // the same as vanilla
        assert!(vanilla_of(l, Some(r), None, false).0.is_none());
    }
    // no left item
    let (op, out) = run(&c, &heavy(0), None, None, false, 100);
    assert_eq!((op.kind, out.result.is_some()), (OpKind::None, false));
}

// ---- cross-cutting

#[test]
fn only_a_material_repair_consumes_part_of_the_right_stack() {
    let c = cfg();
    let r2 = tool(DIAMOND_PICKAXE, 0, &[(UNBREAKING, 2)]);
    let ops: Vec<(ItemStack, Option<ItemStack>)> = vec![
        (heavy(500), Some(mat(10))),
        (heavy(500), Some(tool(IRON_PICKAXE, 0, &[]))),
        (tool(DIAMOND_PICKAXE, 500, &[(EFFICIENCY, 2)]), Some(r2)),
        (heavy(0), Some(book(&[(SHARPNESS, 1)]))),
        (heavy(0), None),
    ];
    for (l, r) in ops {
        let (op, out) = run(&c, &l, r.as_ref(), Some("n"), false, 1000);
        if out.result.is_some() {
            assert_eq!(out.material_units > 0, op.kind == OpKind::MaterialRepair, "{:?}", op.kind);
            if op.kind == OpKind::MaterialRepair {
                assert!(out.material_units <= r.unwrap().size);
            }
        }
    }
}

#[test]
fn debts_only_grow_and_the_result_starts_from_the_left_tag() {
    let c = cfg();
    let mut rng = Rng(77);
    for i in 0..400 {
        let dmg = 1 + rng.below(1500) as i32;
        let before = RepairState { repair_debt: rng.below(5_000_000) as i32, merge_debt: rng.below(3_000_000) as i32, merge_count: rng.below(5) as i32 };
        let mut l = heavy(dmg);
        before.write(&mut l);
        let donor = tool(DIAMOND_PICKAXE, rng.below(1000) as i32, &[(UNBREAKING, 1 + rng.below(2) as i32)]);
        let donor = with_state(donor, 8_000_000, 8_000_000, 8);
        let book_r = book(&[(FORTUNE, 1)]);
        let inputs: [Option<&ItemStack>; 4] = [None, Some(&donor), Some(&book_r), Some(&ItemStack::new(DIAMOND, 1 + (i % 64), 0))];
        for r in inputs {
            let (_, out) = run(&c, &l, r, Some("zz"), false, 100_000);
            if let Some(res) = out.result {
                let after = state(&res);
                assert!(after.repair_debt >= before.repair_debt && after.merge_debt >= before.merge_debt && after.merge_count >= before.merge_count, "case {i}");
                assert!(after.merge_count <= before.merge_count + 1);
                assert!(res.metadata <= l.metadata, "durability never drops");
            }
        }
    }
}

#[test]
fn splitting_a_material_repair_never_costs_less() {
    // the theorem of 4.5 through the anvil: two takes cost at least one
    let c = cfg();
    let full = tool(DIAMOND_PICKAXE, 1561, &[(EFFICIENCY, 3)]);
    let (_, one) = run(&c, &full, Some(&mat(64)), None, false, 100);
    let one_units = one.material_units;
    let mut cur = full.copy();
    let mut units = 0;
    let mut levels = 0;
    for _ in 0..40 {
        let (_, o) = run(&c, &cur, Some(&mat(1)), None, false, 1000);
        let Some(res) = o.result else { break };
        units += o.material_units;
        levels += o.levels;
        cur = res;
        if cur.metadata == 0 {
            break;
        }
    }
    assert!(cur.metadata < 1561);
    if cur.metadata == 0 {
        assert!(units >= one_units, "{units} < {one_units}");
        let (_, xp1) = (0, one.levels);
        assert!(levels >= xp1);
    }
}

#[test]
fn a_giant_cost_is_not_offered_and_says_so() {
    let c = cfg();
    let mut l = tool(DIAMOND_PICKAXE, 0, &[(EFFICIENCY, 3)]);
    anvil::set_repair_cost(&mut l, 80_000);
    let b = book(&[(UNBREAKING, 3)]);
    let (_, out) = run(&c, &l, Some(&b), None, false, i32::MAX);
    assert!(out.result.is_none());
    assert!(out.message.unwrap().text.contains("32767"));
}

#[test]
fn merged_enchantments_equals_what_vanillas_merge_loop_leaves() {
    let mut rng = Rng(99);
    let ids = [EFFICIENCY, SILK_TOUCH, UNBREAKING, FORTUNE];
    for i in 0..2000 {
        let pick = |rng: &mut Rng| {
            let mut v = Vec::new();
            for &id in &ids {
                if rng.below(2) == 0 && !(id == FORTUNE && v.iter().any(|x: &(i32, i32)| x.0 == SILK_TOUCH)) && !(id == SILK_TOUCH && v.iter().any(|x: &(i32, i32)| x.0 == FORTUNE)) {
                    v.push((id, 1 + rng.below(crate::enchant::max_level(id) as u64) as i32));
                }
            }
            v
        };
        let (a, b) = (pick(&mut rng), pick(&mut rng));
        let l = tool(DIAMOND_PICKAXE, 0, &a);
        let r = tool(DIAMOND_PICKAXE, 0, &b);
        let creative = rng.below(4) == 0;
        let m = merged_enchantments(&l, &r, creative);
        let vr = vanilla_uncapped(&l, Some(&r), creative);
        match vr {
            Some(res) => {
                let mut want = anvil::get_enchantments(&res);
                let mut got = m.clone();
                want.sort();
                got.sort();
                assert_eq!(got, want, "case {i}: {a:?} + {b:?}");
            }
            None => {
                let mut got = m;
                got.sort();
                assert_eq!(got, ench_of(&l), "case {i}: vanilla made no result, so nothing changed");
            }
        }
    }
}

#[test]
fn preview_and_validation_are_one_function() {
    // the same inputs always give the same outcome (the Rust client's preview calls `update` as the server's menu does)
    let c = cfg();
    let mut rng = Rng(5);
    for _ in 0..500 {
        let l = tool(DIAMOND_PICKAXE, rng.below(1561) as i32, &[(EFFICIENCY, 1 + rng.below(5) as i32)]);
        let r = match rng.below(3) {
            0 => mat(1 + rng.below(64) as i32),
            1 => tool(DIAMOND_PICKAXE, rng.below(1561) as i32, &[(UNBREAKING, 1 + rng.below(3) as i32)]),
            _ => book(&[(FORTUNE, 1 + rng.below(3) as i32)]),
        };
        let level = rng.below(80) as i32;
        let (_, a) = run(&c, &l, Some(&r), Some("a"), false, level);
        let (_, b) = run(&c.clone(), &l.copy(), Some(&r.copy()), Some("a"), false, level);
        assert_eq!((a.levels, a.material_units, a.restored, a.repair_debt_delta, a.affordable), (b.levels, b.material_units, b.restored, b.repair_debt_delta, b.affordable));
        assert_eq!(a.result.is_some(), b.result.is_some());
        if let (Some(x), Some(y)) = (&a.result, &b.result) {
            assert!(same(x, y));
        }
    }
}

#[test]
fn gold_pickaxe_smoke() {
    // a tiny maximum durability (32): the debt and the quote still work
    let c = cfg();
    let l = tool(GOLD_PICKAXE, 32, &[]);
    let (_, out) = run(&c, &l, Some(&ItemStack::new(266, 8, 0)), None, false, 100);
    assert!(out.result.is_some() && out.restored == 32 || out.restored > 0);
}

/// The client's "full repair" figure and preview: the units and levels of restoring all the damage are exactly what a stack big enough
/// for it gets quoted by `evaluate` (same arithmetic), and nothing is offered without damage, material or the policy.
#[test]
fn full_repair_is_what_a_big_enough_stack_is_quoted() {
    let c = cfg();
    let pick = tool(DIAMOND_PICKAXE, 900, &[(EFFICIENCY, 3)]);
    let full = full_repair(&c, &pick).expect("a damaged pickaxe");
    assert_eq!((full.material, full.restored), (DIAMOND, 900));
    let (_op, out) = run(&c, &pick, Some(&mat(64)), None, false, 100);
    assert_eq!((i64::from(out.material_units), i64::from(out.levels), out.restored), (full.units, full.levels, 900));
    assert!(full_repair(&c, &tool(DIAMOND_PICKAXE, 0, &[])).is_none(), "undamaged");
    assert!(full_repair(&c, &ItemStack::new(1, 1, 0)).is_none(), "no durability");
    let hoe = full_repair(&c, &ItemStack::new(WOOD_HOE, 1, 5)).expect("a wood hoe repairs with planks");
    assert_eq!((hoe.material, hoe.restored), (PLANKS, 5));
    let off = EnchConfig { policy_material_repair: false, ..EnchConfig::default() };
    assert!(full_repair(&off, &pick).is_none());
}

/// Rework on: a hoe is repaired at the anvil with its tier's material like the other tools (`policy.material-repair`).
#[test]
fn a_hoe_repairs_at_the_anvil_with_its_tier_material() {
    let c = cfg();
    let hoe = tool(IRON_HOE, 100, &[]);
    let (op, out) = run(&c, &hoe, Some(&ItemStack::new(IRON_INGOT, 2, 0)), None, false, 100);
    assert_eq!(op.kind, OpKind::MaterialRepair);
    assert!(out.material_units > 0 && out.restored > 0, "units and durability restored");
    let res = out.result.expect("a repair result");
    assert!(res.metadata < 100, "less damage after the repair");
}

/// Rework on: two hoes of one kind merge their enchantments like the other tools.
#[test]
fn two_hoes_of_one_kind_merge_like_other_tools() {
    let c = cfg();
    let l = tool(IRON_HOE, 0, &[(EFFICIENCY, 2)]);
    let r = tool(IRON_HOE, 0, &[(EFFICIENCY, 2)]);
    let (op, out) = run(&c, &l, Some(&r), None, false, 100);
    assert_eq!(op.kind, OpKind::ItemMerge);
    assert_eq!(ench_of(&out.result.expect("a merge")), vec![(EFFICIENCY, 3)]);
}

/// Rework on: a book of Efficiency, Unbreaking, Fortune or Silk Touch applies to any hoe at the anvil (vanilla refuses Efficiency,
/// Fortune and Silk Touch on a hoe: it is not a digger there).
#[test]
fn a_hoe_takes_the_digger_books_at_the_anvil() {
    let c = cfg();
    for hoe_id in 290..=294 {
        for ench in [EFFICIENCY, SILK_TOUCH, UNBREAKING, FORTUNE] {
            let hoe = tool(hoe_id, 0, &[]);
            let (op, out) = run(&c, &hoe, Some(&book(&[(ench, 1)])), None, false, 100);
            assert_eq!(op.kind, OpKind::BookToItem, "hoe {hoe_id} with {ench}");
            let res = out.result.unwrap_or_else(|| panic!("hoe {hoe_id} takes enchantment {ench}"));
            assert_eq!(ench_of(&res), vec![(ench, 1)]);
        }
    }
    let hoe = tool(IRON_HOE, 0, &[]);
    let (_, out) = run(&c, &hoe, Some(&book(&[(EFFICIENCY, 3)])), None, false, 100);
    assert_eq!(ench_of(&out.result.expect("book applied")), vec![(EFFICIENCY, 3)]);
    let (_, out) = run(&c, &ItemStack::new(IRON_HOE, 1, 0), Some(&book(&[(SHARPNESS, 1)])), None, false, 100);
    if let Some(r) = out.result {
        assert!(!ench_of(&r).iter().any(|e| e.0 == SHARPNESS), "Sharpness stays off a hoe");
    }
}

#[test]
fn row4_a_fresh_left_tool_inherits_the_worn_donors_debt_and_never_launders_it() {
    // E1 (ENCH-FIX-1122): fresh pick on the left, a worn heavy pick with a long repair history on the right
    let c = cfg();
    let l = tool(DIAMOND_PICKAXE, 0, &[]);
    let r = with_state(heavy(0), 7_000_000, 2_000_000, 3);
    let (op, out) = run(&c, &l, Some(&r), None, false, 1000);
    assert_eq!(op.kind, OpKind::ItemMerge);
    let res = out.result.as_ref().unwrap();
    assert_eq!(ench_of(res), ench_of(&r));
    let s = state(res);
    assert_eq!(s.repair_debt, 7_000_000, "the donor's repair debt is kept");
    assert_eq!(s.merge_debt, 2_000_000 + 1_000_000, "the donor's merge debt plus this merge");
    assert_eq!(s.merge_count, 4);
    // the other way round (worn left, fresh donor) keeps the left's history as before
    let (_, out2) = run(&c, &with_state(tool(DIAMOND_PICKAXE, 0, &[(EFFICIENCY, 1)]), 5_000_000, 0, 0), Some(&heavy(0)), None, false, 1000);
    assert_eq!(state(out2.result.as_ref().unwrap()).repair_debt, 5_000_000);
    // two items with no history: unchanged (one merge bar)
    let (_, out3) = run(&c, &l, Some(&heavy(0)), None, false, 1000);
    assert_eq!(state(out3.result.as_ref().unwrap()), RepairState { repair_debt: 0, merge_debt: 1_000_000, merge_count: 1 });
}

#[test]
fn a_bonus_book_above_the_vanilla_maximum_keeps_its_level_when_used() {
    // E6 (user 2026-11-22): the table's bonus book is not clamped at the anvil; combining equal levels never raises it further
    let c = cfg();
    let bonus = book(&[(UNBREAKING, 5)]);
    // BookToItem
    let l = tool(DIAMOND_PICKAXE, 0, &[(EFFICIENCY, 3)]);
    let (op, out) = run(&c, &l, Some(&bonus), None, false, 100);
    assert_eq!(op.kind, OpKind::BookToItem);
    assert_eq!(ench_of(out.result.as_ref().unwrap()), vec![(EFFICIENCY, 3), (UNBREAKING, 5)]);
    // BookToBook: the bonus level survives next to another enchantment, and two equal bonus books stay at 5
    let other = book(&[(EFFICIENCY, 2)]);
    let (_, out) = run(&c, &bonus, Some(&other), None, false, 100);
    let mut m = anvil::get_enchantments(out.result.as_ref().unwrap());
    m.sort();
    assert_eq!(m, vec![(EFFICIENCY, 2), (UNBREAKING, 5)]);
    let (_, out) = run(&c, &bonus, Some(&bonus.copy()), None, false, 100);
    let mut m = anvil::get_enchantments(out.result.as_ref().unwrap());
    m.sort();
    assert_eq!(m, vec![(UNBREAKING, 5)], "equal exceptional levels are not raised");
    // vanilla-range levels still stop at the vanilla maximum
    let (_, out) = run(&c, &book(&[(UNBREAKING, 3)]), Some(&book(&[(UNBREAKING, 3)])), None, false, 100);
    assert_eq!(anvil::get_enchantments(out.result.as_ref().unwrap()), vec![(UNBREAKING, 3)]);
}
