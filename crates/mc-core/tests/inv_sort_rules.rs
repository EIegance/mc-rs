//! EXT-SORT-5: player layouts, best-item ranking, presets and the layouts file (design
//! `docs/extensions/inventory-sorting-design.md` 4, 5, 13 and tests 14.1). Pure functions, no oracle golden.

#![allow(clippy::needless_range_loop)]

use std::cmp::Reverse;

use mc_core::enchant::add_enchantment;
use mc_core::inv_sort::groups_table::{GROUPS, ROWS, SUBGROUPS};
use mc_core::inv_sort::key::lookup;
use mc_core::inv_sort::rank::{
    best_key, ench_level, effective_uses, food_key, food_of, is_building_block, is_worn, tool_of, uses_left, RankOptions, Tier, FOODS,
};
use mc_core::inv_sort::rules::{parse_slot_name, slot_name, subgroup_index, group_index, LayoutError, HOTBAR, SLOTS};
use mc_core::inv_sort::{
    max_stack, merged_multiset, preset, presets, resolve, sort_key, FreeHotbar, Kind, Layout, Options, Order, Pick, Prefer,
    Rule, SlotState, SortingFile, ToolType, FORMAT, PRESET_NAMES,
};
use mc_core::item::ItemStack;
use mc_core::item_table::ITEMS;
use mc_jvm::JavaRandom;

fn st(id: i32, size: i32, meta: i32) -> ItemStack {
    ItemStack::new(id, size, meta)
}

fn ench(mut s: ItemStack, id: i32, lvl: i32) -> ItemStack {
    add_enchantment(&mut s, id, lvl);
    s
}

fn tool(id: i32, damage: i32) -> ItemStack {
    st(id, 1, damage)
}

const OPTS: RankOptions = RankOptions { save_worn: true, worn_percent: 5, worn_min_uses: 2 };

/// The tools of `t` sorted from the worst to the best by `best_key`.
fn worst_to_best(t: ToolType, stacks: Vec<ItemStack>, pick: Pick, prefer: Prefer, o: &RankOptions) -> Vec<ItemStack> {
    let mut v: Vec<_> = stacks.into_iter().map(|s| (best_key(t, &s, pick, prefer, o), s)).collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v.into_iter().map(|x| x.1).collect()
}

fn ids(v: &[ItemStack]) -> Vec<i32> {
    v.iter().map(|s| s.id).collect()
}

// ---------------------------------------------------------------- the tables

#[test]
fn tier_table_matches_the_item_table() {
    for t in ToolType::ALL {
        for (i, &id) in t.ids().iter().enumerate() {
            let p = ITEMS.iter().find(|p| p.id == id).unwrap_or_else(|| panic!("{} id {id} is not an item", t.word()));
            assert_eq!(p.max_stack_size, 1, "{id} does not stack");
            if t.ids().len() == 5 {
                let tier = [Tier::Wood, Tier::Stone, Tier::Iron, Tier::Gold, Tier::Diamond][i];
                assert_eq!(p.max_damage, tier.durability(), "{} id {id}", t.word());
                assert_eq!(tool_of(id), Some((t, Some(tier))));
            } else {
                assert!(p.max_damage > 0, "{} id {id} is damageable", t.word());
                assert_eq!(tool_of(id), Some((t, None)));
            }
        }
    }
    // no id belongs to two types
    let mut all: Vec<i32> = ToolType::ALL.iter().flat_map(|t| t.ids().iter().copied()).collect();
    let n = all.len();
    all.sort_unstable();
    all.dedup();
    assert_eq!(all.len(), n);
    // the tools group of the table lists them (the carrot on a stick is under transport)
    for t in ToolType::ALL {
        for &id in t.ids() {
            assert!(lookup(id, 0).is_some(), "{id} has a row");
        }
    }
}

#[test]
fn food_table_is_the_food_group() {
    let food_group = group_index("food").unwrap();
    for f in FOODS {
        assert!(ITEMS.iter().any(|p| p.id == f.0), "food id {} exists", f.0);
        let g = lookup(f.0, 0).unwrap().group;
        assert!(g == food_group || g == group_index("brewing").unwrap(), "{} is food or a brewing ingredient (spider eye)", f.0);
    }
    // every row of the food group is either a FoodItem or one of the two that are not eaten
    for r in ROWS.iter().filter(|r| r.group == food_group) {
        assert!(food_of(r.id).is_some() || r.id == 354 || r.id == 335, "{} is food", r.id);
    }
    // avoided food
    for id in [367, 375, 394, 365, 322, 396] {
        assert!(food_of(id).unwrap().avoided, "{id}");
    }
    assert!(!food_of(364).unwrap().avoided);
}

#[test]
fn building_blocks_are_the_building_groups_blocks() {
    assert!(is_building_block(3, 0)); // dirt
    assert!(is_building_block(4, 0)); // cobblestone
    assert!(is_building_block(5, 2)); // birch planks
    assert!(is_building_block(35, 5)); // wool
    assert!(is_building_block(45, 0)); // bricks
    assert!(!is_building_block(50, 0)); // torch
    assert!(!is_building_block(280, 0)); // stick
    assert!(!is_building_block(364, 0)); // steak
    assert!(!is_building_block(54, 0)); // chest: storage
    for r in ROWS.iter().filter(|r| r.id >= 256) {
        assert!(!is_building_block(r.id, r.meta.max(0)), "{} is an item", r.id);
    }
}

// ---------------------------------------------------------------- ranking

#[test]
fn pickaxe_tiers_order_wood_gold_stone_iron_diamond() {
    let v = worst_to_best(
        ToolType::Pickaxe,
        vec![tool(278, 0), tool(270, 0), tool(257, 0), tool(285, 0), tool(274, 0)],
        Pick::Best,
        Prefer::Any,
        &OPTS,
    );
    assert_eq!(ids(&v), vec![270, 285, 274, 257, 278], "wood < gold < stone < iron < diamond");
    // an axe: speed decides, so gold (12) beats diamond (8) and iron (6)
    let v = worst_to_best(ToolType::Axe, vec![tool(279, 0), tool(271, 0), tool(258, 0), tool(286, 0), tool(275, 0)], Pick::Best, Prefer::Any, &OPTS);
    assert_eq!(ids(&v), vec![271, 275, 258, 279, 286]);
    // a sword: damage 4/5/6/7 (gold = wood); the tie goes to the longer lasting wood sword
    let v = worst_to_best(ToolType::Sword, vec![tool(276, 0), tool(268, 0), tool(267, 0), tool(283, 0), tool(272, 0)], Pick::Best, Prefer::Any, &OPTS);
    assert_eq!(ids(&v), vec![283, 268, 272, 267, 276]);
    // a hoe: only the uses left count
    let v = worst_to_best(ToolType::Hoe, vec![tool(293, 0), tool(290, 0), tool(292, 0), tool(294, 0), tool(291, 0)], Pick::Best, Prefer::Any, &OPTS);
    assert_eq!(ids(&v), vec![294, 290, 291, 292, 293]);
}

#[test]
fn damage_and_unbreaking_change_the_uses_left() {
    let fresh = tool(257, 0);
    assert_eq!(uses_left(&fresh), 251);
    assert_eq!(uses_left(&tool(257, 250)), 1);
    assert_eq!(effective_uses(&ench(tool(257, 0), 34, 2)), 251 * 3);
    // same tier: the less damaged one is better
    let v = worst_to_best(ToolType::Pickaxe, vec![tool(257, 10), tool(257, 100), tool(257, 0)], Pick::Best, Prefer::Any, &OPTS);
    assert_eq!(v.iter().map(|s| s.metadata).collect::<Vec<_>>(), vec![100, 10, 0]);
    // Unbreaking beats a little more damage
    let v = worst_to_best(ToolType::Pickaxe, vec![tool(257, 5), ench(tool(257, 100), 34, 3)], Pick::Best, Prefer::Any, &OPTS);
    assert_eq!(v[1].metadata, 100, "Unbreaking III on a half worn pick is ahead on the Unbreaking key");
}

#[test]
fn worn_threshold_is_five_percent_with_at_least_two_uses() {
    // diamond pickaxe: 1561 uses, 5 % is 78.05
    assert!(is_worn(&tool(278, 1561 - 77), &OPTS)); // 78 uses left (damage 1484)
    assert!(!is_worn(&tool(278, 1561 - 78), &OPTS)); // 79 left
    assert!(is_worn(&tool(278, 1560), &OPTS)); // 2 left
    // stone pickaxe: 131 uses, 6.55 %
    assert!(is_worn(&tool(274, 131 - 5), &OPTS)); // 6 left
    assert!(!is_worn(&tool(274, 131 - 6), &OPTS)); // 7 left
    // golden pickaxe: 5 % of 32 is 1.6, the minimum of 2 uses applies
    assert!(is_worn(&tool(285, 32), &OPTS)); // 1 left
    assert!(!is_worn(&tool(285, 31), &OPTS)); // 2 left
    // Save Worn Tools off: nothing is worn; stacks without durability never are
    assert!(!is_worn(&tool(278, 1560), &RankOptions { save_worn: false, ..OPTS }));
    assert!(!is_worn(&st(4, 1, 0), &OPTS));
    // the other percentages and minimum are honoured
    let strict = RankOptions { save_worn: true, worn_percent: 20, worn_min_uses: 10 };
    assert!(is_worn(&tool(257, 250 - 40), &strict)); // 41 left, 20 % of 250 is 50
    assert!(!is_worn(&tool(257, 250 - 50), &strict));
}

#[test]
fn a_worn_diamond_pick_ranks_after_a_fresh_stone_pick() {
    let worn_diamond = tool(278, 1561 - 3);
    let fresh_stone = tool(274, 0);
    let v = worst_to_best(ToolType::Pickaxe, vec![worn_diamond.copy(), fresh_stone.copy()], Pick::Best, Prefer::Any, &OPTS);
    assert_eq!(ids(&v), vec![278, 274]);
    // with Save Worn Tools off the diamond one wins again
    let off = RankOptions { save_worn: false, ..OPTS };
    let v = worst_to_best(ToolType::Pickaxe, vec![worn_diamond, fresh_stone], Pick::Best, Prefer::Any, &off);
    assert_eq!(ids(&v), vec![274, 278]);
}

#[test]
fn prefer_and_enchantment_keys() {
    // Prefer Fortune: a fortune wooden pick is ahead of a plain diamond one; without it the diamond one wins
    let fortune_wood = ench(tool(270, 0), 35, 3);
    let diamond = tool(278, 0);
    let v = worst_to_best(ToolType::Pickaxe, vec![fortune_wood.copy(), diamond.copy()], Pick::Best, Prefer::Fortune, &OPTS);
    assert_eq!(ids(&v), vec![278, 270]);
    let v = worst_to_best(ToolType::Pickaxe, vec![fortune_wood.copy(), diamond.copy()], Pick::Best, Prefer::Any, &OPTS);
    assert_eq!(ids(&v), vec![270, 278]);
    // Prefer Silk Touch / No Silk Touch
    let silk = ench(tool(257, 0), 33, 1);
    let plain = tool(257, 0);
    let v = worst_to_best(ToolType::Pickaxe, vec![silk.copy(), plain.copy()], Pick::Best, Prefer::SilkTouch, &OPTS);
    assert!(v[1].nbt.is_some());
    let v = worst_to_best(ToolType::Pickaxe, vec![silk, plain], Pick::Best, Prefer::NoSilkTouch, &OPTS);
    assert!(v[1].nbt.is_none());
    // the preference stays behind "usable": a worn Fortune pick is not preferred over a usable plain one
    let worn_fortune = ench(tool(278, 1561 - 2), 35, 3);
    let v = worst_to_best(ToolType::Pickaxe, vec![worn_fortune, tool(270, 0)], Pick::Best, Prefer::Fortune, &OPTS);
    assert_eq!(ids(&v), vec![278, 270]);
    // Efficiency raises the speed: efficiency V iron (6 + 26 = 32) is ahead of a plain diamond pick on speed, but the
    // harvest level comes first
    let eff_iron = ench(tool(257, 0), 32, 5);
    let v = worst_to_best(ToolType::Pickaxe, vec![eff_iron.copy(), tool(278, 0)], Pick::Best, Prefer::Any, &OPTS);
    assert_eq!(ids(&v), vec![257, 278]);
    // ... while for a shovel the speed decides
    let eff_wood_shovel = ench(tool(269, 0), 32, 3);
    let v = worst_to_best(ToolType::Shovel, vec![eff_wood_shovel, tool(277, 0)], Pick::Best, Prefer::Any, &OPTS);
    assert_eq!(ids(&v), vec![277, 269]);
    // sword: Sharpness 1.25 per level (5 quarters): wood sword Sharpness V = 4 + 6.25 = 10.25 > diamond 7
    let sharp = ench(tool(268, 0), 16, 5);
    let v = worst_to_best(ToolType::Sword, vec![sharp, tool(276, 0)], Pick::Best, Prefer::Any, &OPTS);
    assert_eq!(ids(&v), vec![276, 268]);
    // Fire Aspect + Knockback + Looting levels break a tie of damage
    let fire = ench(tool(267, 0), 20, 2);
    let v = worst_to_best(ToolType::Sword, vec![fire, tool(267, 0)], Pick::Best, Prefer::Any, &OPTS);
    assert!(v[1].nbt.is_some());
    // bow: Power, then Flame + Punch + Infinity
    let power = ench(st(261, 1, 0), 48, 2);
    let flame = ench(st(261, 1, 0), 50, 1);
    let v = worst_to_best(ToolType::Bow, vec![flame.copy(), power.copy(), st(261, 1, 0)], Pick::Best, Prefer::Any, &OPTS);
    assert_eq!(ench_level(&v[2], 48), 2);
    let v = worst_to_best(ToolType::Bow, vec![flame.copy(), power], Pick::Best, Prefer::Flame, &OPTS);
    assert_eq!(ench_level(&v[1], 50), 1);
}

#[test]
fn most_worn_uses_old_tools_first_but_never_the_worn_ones() {
    let tools = vec![tool(257, 0), tool(257, 200), tool(257, 100), tool(257, 248)]; // the last has 3 uses (1.2 %)
    let v = worst_to_best(ToolType::Pickaxe, tools.clone(), Pick::MostWorn, Prefer::Any, &OPTS);
    assert_eq!(v.iter().map(|s| s.metadata).collect::<Vec<_>>(), vec![248, 0, 100, 200], "worn last, then the most worn first");
    let v = worst_to_best(ToolType::Pickaxe, tools, Pick::Best, Prefer::Any, &OPTS);
    assert_eq!(v.iter().map(|s| s.metadata).collect::<Vec<_>>(), vec![248, 200, 100, 0]);
}

#[test]
fn food_ranks_hunger_then_saturation_with_avoided_last() {
    let mut v: Vec<_> = [367, 260, 364, 322, 297, 396].iter().map(|&id| (food_key(&st(id, 1, 0)), id)).collect();
    v.sort();
    // golden apple (4/1.2) and golden carrot (6/1.2), rotten flesh are avoided and rank last in turn
    assert_eq!(v.iter().map(|x| x.1).collect::<Vec<_>>(), vec![367, 322, 396, 260, 297, 364]);
}

#[test]
fn quality_rank_puts_the_more_enchanted_tool_first_in_the_sort_key() {
    let plain = tool(257, 10);
    let one = ench(tool(257, 10), 34, 1);
    let two = ench(ench(tool(257, 10), 34, 3), 32, 2);
    let (kp, k1, k2) = (sort_key(&plain, 0), sort_key(&one, 1), sort_key(&two, 2));
    assert!(k2 < k1 && k1 < kp);
    // a block has no quality
    assert_eq!(sort_key(&st(4, 1, 0), 0).quality, 0);
    // metadata is still ahead of quality: the less damaged pickaxe comes first
    assert!(sort_key(&tool(257, 5), 0) < sort_key(&two, 1));
}

// ---------------------------------------------------------------- assignment

fn inv_of(entries: &[(usize, ItemStack)]) -> Vec<Option<ItemStack>> {
    let mut v: Vec<Option<ItemStack>> = vec![None; SLOTS];
    for (i, s) in entries {
        v[*i] = Some(s.copy());
    }
    v
}

fn layout_of(slots: &[(&str, Vec<Rule>)]) -> Layout {
    let mut l = Layout::empty();
    for (name, rules) in slots {
        l.set_rules(parse_slot_name(name).unwrap(), rules.clone()).unwrap();
    }
    l
}

fn ids_at(r: &[Option<ItemStack>], slots: &[&str]) -> Vec<Option<i32>> {
    slots.iter().map(|s| r[parse_slot_name(s).unwrap()].as_ref().map(|x| x.id)).collect()
}

fn run(inv: &[(usize, ItemStack)], lay: &Layout) -> mc_core::inv_sort::Resolved {
    resolve(&inv_of(inv), lay, &Options::default())
}

#[test]
fn two_slots_wanting_one_best_item_get_the_best_and_the_second_best() {
    let lay = layout_of(&[("h1", vec![Rule::tool(ToolType::Pickaxe)]), ("h2", vec![Rule::tool(ToolType::Pickaxe)])]);
    let r = run(&[(20, tool(274, 0)), (21, tool(278, 0)), (22, tool(257, 0)), (23, st(4, 5, 0))], &lay);
    assert_eq!(ids_at(&r.target, &["h1", "h2"]), vec![Some(278), Some(257)]);
    // the stone pick and the cobblestone go to the main inventory, in sort-key order
    assert_eq!(ids_at(&r.target, &["m1", "m2", "m3"]), vec![Some(4), Some(274), None]);
    assert_eq!(r.rule_pass[0], Some(0));
}

#[test]
fn primary_rules_of_all_slots_come_before_any_fallback() {
    // h1 falls back to a pickaxe, h2 wants a pickaxe first: h2 gets the only pickaxe even though h1 is earlier
    let lay = layout_of(&[
        ("h1", vec![Rule::tool(ToolType::Shovel), Rule::tool(ToolType::Pickaxe)]),
        ("h2", vec![Rule::tool(ToolType::Pickaxe)]),
    ]);
    let r = run(&[(10, tool(257, 0))], &lay);
    assert_eq!(ids_at(&r.target, &["h1", "h2"]), vec![None, Some(257)]);
    // with no shovel anywhere and two picks, h1's fallback gets the second best
    let r = run(&[(10, tool(257, 0)), (11, tool(278, 0))], &lay);
    assert_eq!(ids_at(&r.target, &["h1", "h2"]), vec![Some(257), Some(278)]);
    assert_eq!((r.rule_pass[0], r.rule_pass[1]), (Some(1), Some(0)));
}

#[test]
fn fallbacks_in_order_and_unmatched_slots_stay_empty() {
    let lay = layout_of(&[
        ("h1", vec![Rule::Item { id: 50, meta: 0 }, Rule::Item { id: 280, meta: 0 }, Rule::ItemType { id: 4 }]),
        ("h2", vec![Rule::tool(ToolType::Sword)]),
    ]);
    // no torch: the stick; the sword slot gets nothing while dirt is around
    let r = run(&[(15, st(280, 3, 0)), (16, st(4, 9, 0)), (17, st(3, 64, 0))], &lay);
    assert_eq!(ids_at(&r.target, &["h1", "h2"]), vec![Some(280), None]);
    assert_eq!(r.rule_pass[0], Some(1));
    assert_eq!(r.rule_pass[1], None);
    // a torch beats the fallbacks
    let r = run(&[(15, st(280, 3, 0)), (16, st(50, 9, 0))], &lay);
    assert_eq!(ids_at(&r.target, &["h1"]), vec![Some(50)]);
    // the second fallback
    let r = run(&[(16, st(4, 9, 0))], &lay);
    assert_eq!(ids_at(&r.target, &["h1"]), vec![Some(4)]);
    assert_eq!(r.rule_pass[0], Some(2));
}

#[test]
fn item_rule_takes_the_largest_stack_and_ignores_the_damage_of_tools() {
    let lay = layout_of(&[("h1", vec![Rule::Item { id: 4, meta: 0 }]), ("h2", vec![Rule::Item { id: 257, meta: 0 }])]);
    // three cobblestone stacks of one kind merge: 64 + 64 + 22 from 150
    let r = run(&[(20, st(4, 64, 0)), (21, st(4, 64, 0)), (22, st(4, 22, 0)), (23, tool(257, 100))], &lay);
    assert_eq!(r.target[0].as_ref().unwrap().size, 64);
    assert_eq!(r.target[1].as_ref().unwrap().id, 257, "an Item rule on a tool matches any damage");
    let total: i32 = r.target.iter().flatten().filter(|s| s.id == 4).map(|s| s.size).sum();
    assert_eq!(total, 150);
    // an Item rule with another meta does not match (wool colours are kinds)
    let lay = layout_of(&[("h1", vec![Rule::Item { id: 35, meta: 14 }])]);
    let r = run(&[(20, st(35, 4, 0)), (21, st(35, 2, 14))], &lay);
    assert_eq!(r.target[0].as_ref().unwrap().metadata, 14);
    // an Item Type rule takes any wool, the largest stack first
    let lay = layout_of(&[("h1", vec![Rule::ItemType { id: 35 }])]);
    let r = run(&[(20, st(35, 4, 0)), (21, st(35, 2, 14))], &lay);
    assert_eq!(r.target[0].as_ref().unwrap().metadata, 0);
}

#[test]
fn building_block_slots_take_distinct_kinds_by_total_count() {
    let lay = layout_of(&[
        ("h4", vec![Rule::BuildingBlock]),
        ("h5", vec![Rule::BuildingBlock]),
        ("h6", vec![Rule::BuildingBlock]),
    ]);
    // dirt 64 + 64 + 3 (one kind, 131 in all), cobblestone 100, planks 70, glass 5; a pickaxe is not a block
    let r = run(
        &[
            (9, st(3, 64, 0)),
            (10, st(3, 3, 0)),
            (11, st(4, 64, 0)),
            (12, st(4, 36, 0)),
            (13, st(5, 64, 0)),
            (14, st(5, 6, 0)),
            (15, st(20, 5, 0)),
            (16, st(3, 64, 0)),
            (17, tool(257, 0)),
        ],
        &lay,
    );
    assert_eq!(ids_at(&r.target, &["h4", "h5", "h6"]), vec![Some(3), Some(4), Some(5)]);
    assert_eq!(r.target[3].as_ref().unwrap().size, 64);
    // only two kinds: the third slot stays empty instead of getting a second stack of dirt
    let r = run(&[(9, st(3, 64, 0)), (10, st(3, 64, 0)), (11, st(4, 1, 0))], &lay);
    assert_eq!(ids_at(&r.target, &["h4", "h5", "h6"]), vec![Some(3), Some(4), None]);
}

#[test]
fn category_rules_and_their_classes() {
    let stone = group_index("building: stone").unwrap();
    let cobble = subgroup_index(stone, "cobblestone").unwrap();
    let lay = layout_of(&[
        ("h1", vec![Rule::Category { group: stone, subgroup: Some(cobble) }]),
        ("h2", vec![Rule::Category { group: stone, subgroup: None }]),
    ]);
    // h2 (group) comes after h1 (subgroup) in the class order even though h1 is first anyway; the stone-group slot
    // gets the largest of what is left
    let r = run(&[(20, st(4, 10, 0)), (21, st(1, 50, 0)), (22, st(98, 7, 0))], &lay);
    assert_eq!(ids_at(&r.target, &["h1", "h2"]), vec![Some(4), Some(1)]);
    // class order beats slot order: h1 = group, h2 = subgroup; the subgroup slot picks first
    let lay = layout_of(&[
        ("h1", vec![Rule::Category { group: stone, subgroup: None }]),
        ("h2", vec![Rule::Category { group: stone, subgroup: Some(cobble) }]),
    ]);
    let r = run(&[(20, st(4, 10, 0)), (21, st(1, 50, 0))], &lay);
    assert_eq!(ids_at(&r.target, &["h1", "h2"]), vec![Some(1), Some(4)]);
}

#[test]
fn food_and_tool_classes_come_before_categories() {
    let food_group = group_index("food").unwrap();
    let lay = layout_of(&[
        ("h1", vec![Rule::Category { group: food_group, subgroup: None }]),
        ("h2", vec![Rule::Food]),
    ]);
    // Food (best) is class 4, the group class 6: h2 takes the steak, h1 gets what is left
    let r = run(&[(20, st(364, 3, 0)), (21, st(297, 9, 0))], &lay);
    assert_eq!(ids_at(&r.target, &["h1", "h2"]), vec![Some(297), Some(364)]);
}

#[test]
fn keep_empty_locked_and_kept() {
    let mut lay = Layout::empty();
    lay.set_state(parse_slot_name("h1").unwrap(), SlotState::Locked).unwrap();
    lay.set_state(parse_slot_name("h2").unwrap(), SlotState::KeepEmpty).unwrap();
    lay.set_kept(parse_slot_name("h3").unwrap(), true).unwrap();
    assert_eq!(lay.kept().iter().filter(|k| **k).count(), 1);
    assert!(lay.kept()[2]);
    assert!(!lay.is_empty());
    // the locked slot's stack stays, is not merged with the identical stacks elsewhere, and is not used by rules
    let lay2 = {
        let mut l = lay.clone();
        l.set_rules(parse_slot_name("h4").unwrap(), vec![Rule::ItemType { id: 4 }]).unwrap();
        l
    };
    let r = run(&[(0, st(4, 30, 0)), (1, st(280, 1, 0)), (20, st(4, 20, 0)), (21, st(4, 20, 0))], &lay2);
    assert_eq!(r.target[0].as_ref().unwrap().size, 30, "locked stays");
    assert!(r.target[1].is_none(), "keep empty has no content: its stack moved out");
    assert_eq!(r.target[3].as_ref().unwrap().size, 40, "h4 takes the merged 40");
    // the stick went to the main inventory
    assert_eq!(r.target[HOTBAR].as_ref().unwrap().id, 280);
    // "kept" has no effect on the arrangement
    let mut with_kept = Layout::empty();
    with_kept.set_kept(0, true).unwrap();
    let plain = run(&[(5, st(4, 1, 0)), (30, st(280, 1, 0))], &Layout::empty());
    let kept = run(&[(5, st(4, 1, 0)), (30, st(280, 1, 0))], &with_kept);
    for i in 0..SLOTS {
        assert_eq!(plain.target[i].as_ref().map(|s| (s.id, s.size)), kept.target[i].as_ref().map(|s| (s.id, s.size)));
    }
}

#[test]
fn keep_empty_slots_receive_stacks_only_when_the_inventory_is_full() {
    let mut lay = Layout::empty();
    lay.set_state(parse_slot_name("m27").unwrap(), SlotState::KeepEmpty).unwrap();
    lay.set_rules(0, vec![Rule::tool(ToolType::Sword)]).unwrap();
    // 34 distinct kinds fill every free cell (h2..h9, m1..m26); the sword slot and Keep Empty stay empty
    let mut entries: Vec<(usize, ItemStack)> = Vec::new();
    for m in 0..16 {
        entries.push((entries.len() + 1, st(35, 1, m)));
    }
    for m in 0..16 {
        entries.push((entries.len() + 1, st(351, 1, m)));
    }
    entries.push((33, st(1, 1, 0)));
    entries.push((34, st(2, 1, 0)));
    let r = run(&entries, &lay);
    assert!(r.target[0].is_none() && r.target[SLOTS - 1].is_none());
    assert_eq!(r.overflow, 0);
    assert_eq!(r.target.iter().flatten().count(), 34);
    // a 35th kind in the Keep Empty slot has nowhere to go but the empty ruled slot (m27 back to h1: h1)
    entries.push((SLOTS - 1, st(3, 1, 0)));
    let r = run(&entries, &lay);
    assert!(r.target[0].is_some() && r.target[SLOTS - 1].is_none());
    assert_eq!(r.overflow, 1);
    // a 36th kind (it sits in the unmatched sword slot) fills Keep Empty as the last resort
    entries.push((0, st(4, 1, 0)));
    let r = run(&entries, &lay);
    assert!(r.target.iter().all(Option::is_some));
    assert_eq!(r.overflow, 2);
}

#[test]
fn keep_and_fill_for_unruled_hotbar_slots() {
    // a sword rule on h1; h2 and h3 hold the sword and a loose torch stack
    let lay = layout_of(&[("h1", vec![Rule::tool(ToolType::Sword)])]);
    let inv = inv_of(&[(1, tool(276, 0)), (2, st(50, 4, 0)), (3, st(280, 2, 0)), (12, st(4, 64, 0))]);
    let keep = resolve(&inv, &lay, &Options::default());
    // the sword moves to h1; h2, which held it, receives what h1 held before (nothing), so it stays empty
    assert_eq!(ids_at(&keep.target, &["h1", "h2", "h3", "h4"]), vec![Some(276), None, Some(50), Some(280)]);
    // the stone is the only main inventory stack
    assert_eq!(keep.target[HOTBAR].as_ref().unwrap().id, 4);
    let fill = resolve(&inv, &lay, &Options { free_hotbar: FreeHotbar::Fill, ..Options::default() });
    // Fill: the torch and the sticks leave the hotbar for the main inventory (sorted: stone, then the rest)
    assert_eq!(ids_at(&fill.target, &["h1", "h2", "h3", "h4"]), vec![Some(276), None, None, None]);
    assert_eq!(fill.target.iter().flatten().count(), 4);
}

#[test]
fn the_unruled_slot_receives_what_the_rule_slot_held() {
    // h1 wants a pickaxe and holds torches; h5 holds the pickaxe: after the rule, h5 gets the torches (the swap)
    let lay = layout_of(&[("h1", vec![Rule::tool(ToolType::Pickaxe)])]);
    let r = run(&[(0, st(50, 8, 0)), (4, tool(257, 0))], &lay);
    assert_eq!(ids_at(&r.target, &["h1", "h5"]), vec![Some(257), Some(50)]);
    // a rule slot that held something the pool no longer has, and an unruled slot that lost its stack: stays empty
    let lay = layout_of(&[("h1", vec![Rule::tool(ToolType::Pickaxe)]), ("h2", vec![Rule::ItemType { id: 50 }])]);
    let r = run(&[(0, st(50, 8, 0)), (4, tool(257, 0))], &lay);
    assert_eq!(ids_at(&r.target, &["h1", "h2", "h5"]), vec![Some(257), Some(50), None]);
}

#[test]
fn the_main_inventory_follows_the_inventory_order() {
    let inv = [(9, st(280, 1, 0)), (10, st(4, 1, 0)), (12, st(1, 1, 0)), (30, st(3, 1, 0))];
    let rows = run(&inv, &Layout::empty());
    let ids: Vec<_> = (HOTBAR..HOTBAR + 4).map(|i| rows.target[i].as_ref().map(|s| s.id)).collect();
    assert_eq!(ids, vec![Some(3), Some(1), Some(4), Some(280)], "natural blocks, stone, cobblestone, then the stick");
    let cols = resolve(&inv_of(&inv), &Layout::empty(), &Options { inventory_order: Order::Columns, ..Options::default() });
    // columns of three: slots m1, m10, m19 then m2, ...
    assert_eq!(cols.target[HOTBAR].as_ref().unwrap().id, 3);
    assert_eq!(cols.target[HOTBAR + 9].as_ref().unwrap().id, 1);
    assert_eq!(cols.target[HOTBAR + 18].as_ref().unwrap().id, 4);
    assert_eq!(cols.target[HOTBAR + 1].as_ref().unwrap().id, 280);
}

#[test]
fn oversize_stacks_do_not_break_the_pool() {
    // 64 ender pearls (limit 16) in one slot: the pool splits them into four stacks of 16
    let inv = inv_of(&[(3, st(368, 64, 0))]);
    let r = resolve(&inv, &Layout::empty(), &Options::default());
    let sizes: Vec<i32> = r.target.iter().flatten().map(|s| s.size).collect();
    assert_eq!(sizes.iter().sum::<i32>(), 64);
    assert!(sizes.iter().all(|&s| s <= max_stack(368)));
}

// ---------------------------------------------------------------- random inventories

const POOL_IDS: [i32; 40] = [
    1, 2, 3, 4, 5, 6, 17, 20, 35, 45, 50, 54, 263, 280, 264, 265, 266, 295, 296, 325, 326, 332, 344, 351, 364, 297, 260, 322, 367,
    368, 257, 270, 274, 278, 285, 267, 276, 268, 261, 346,
];

fn random_stack(rnd: &JavaRandom) -> ItemStack {
    let id = POOL_IDS[rnd.next_int_bounded(POOL_IDS.len() as i32) as usize];
    let max = max_stack(id);
    let dmg = mc_core::item::by_id(id).unwrap().max_damage;
    let meta = if dmg > 0 { rnd.next_int_bounded(dmg + 2) } else if matches!(id, 35 | 351 | 17 | 5 | 322) { rnd.next_int_bounded(3) } else { 0 };
    let mut s = st(id, 1 + rnd.next_int_bounded(max), meta);
    if dmg > 0 {
        for _ in 0..rnd.next_int_bounded(3) {
            add_enchantment(&mut s, [16, 20, 32, 33, 34, 35, 48, 50][rnd.next_int_bounded(8) as usize], 1 + rnd.next_int_bounded(3));
        }
    }
    s
}

fn random_rule(rnd: &JavaRandom) -> Rule {
    match rnd.next_int_bounded(8) {
        0 => Rule::Item { id: POOL_IDS[rnd.next_int_bounded(40) as usize], meta: 0 },
        1 => Rule::ItemType { id: POOL_IDS[rnd.next_int_bounded(40) as usize] },
        2 => {
            let g = rnd.next_int_bounded(GROUPS.len() as i32) as u8;
            let subs: Vec<usize> = (0..SUBGROUPS.len()).filter(|&i| SUBGROUPS[i].group == g).collect();
            let sub = (rnd.next_boolean() && !subs.is_empty()).then(|| subs[rnd.next_int_bounded(subs.len() as i32) as usize] as u8);
            Rule::Category { group: g, subgroup: sub }
        }
        3 | 4 => {
            let t = ToolType::ALL[rnd.next_int_bounded(10) as usize];
            let prefs: Vec<Prefer> = Prefer::ALL.iter().copied().filter(|p| p.applies_to(t)).collect();
            Rule::Tool {
                tool: t,
                pick: if rnd.next_boolean() { Pick::Best } else { Pick::MostWorn },
                prefer: prefs[rnd.next_int_bounded(prefs.len() as i32) as usize],
            }
        }
        5 => Rule::Food,
        _ => Rule::BuildingBlock,
    }
}

fn random_layout(rnd: &JavaRandom) -> Layout {
    let mut l = Layout::empty();
    for i in 0..SLOTS {
        match rnd.next_int_bounded(10) {
            0 => l.set_state(i, SlotState::Locked).unwrap(),
            1 => l.set_state(i, SlotState::KeepEmpty).unwrap(),
            2..=5 if i < 14 || rnd.next_int_bounded(6) == 0 => {
                let n = 1 + rnd.next_int_bounded(3);
                l.set_rules(i, (0..n).map(|_| random_rule(rnd)).collect()).unwrap();
            }
            _ => {}
        }
        if rnd.next_int_bounded(8) == 0 {
            l.set_kept(i, true).unwrap();
        }
    }
    l
}

fn canon(stacks: impl Iterator<Item = ItemStack>) -> Vec<(Kind, Reverse<i32>)> {
    let mut v: Vec<_> = stacks.map(|s| (Kind::of(&s), Reverse(s.size))).collect();
    v.sort();
    v
}

#[test]
fn random_inventories_resolve_to_valid_permutations() {
    let rnd = JavaRandom::new(5_150);
    let mut stable = 0;
    for case in 0..3000 {
        let lay = random_layout(&rnd);
        let fill = rnd.next_boolean();
        let o = Options {
            free_hotbar: if fill { FreeHotbar::Fill } else { FreeHotbar::Keep },
            inventory_order: [Order::Rows, Order::Columns, Order::Groups, Order::GroupColumns][rnd.next_int_bounded(4) as usize],
            rank: RankOptions { save_worn: rnd.next_boolean(), ..RankOptions::default() },
        };
        // 0..36 stacks; sometimes nearly full so that the overflow rule runs
        let n = if rnd.next_int_bounded(3) == 0 { 30 + rnd.next_int_bounded(7) } else { rnd.next_int_bounded(25) } as usize;
        let mut inv: Vec<Option<ItemStack>> = vec![None; SLOTS];
        let mut order: Vec<usize> = (0..SLOTS).collect();
        for i in (1..SLOTS).rev() {
            order.swap(i, rnd.next_int_bounded(i as i32 + 1) as usize);
        }
        for &slot in order.iter().take(n) {
            inv[slot] = Some(random_stack(&rnd));
        }
        let before = inv.clone();
        let r = resolve(&inv, &lay, &o);
        assert_eq!(inv.iter().flatten().count(), before.iter().flatten().count());
        assert_eq!(r.target.len(), SLOTS);
        // locked slots are untouched
        for i in 0..SLOTS {
            if lay.slots[i].state == SlotState::Locked {
                assert_eq!(r.target[i].as_ref().map(|s| (s.id, s.size, s.metadata)), inv[i].as_ref().map(|s| (s.id, s.size, s.metadata)), "case {case} slot {i}");
            }
        }
        // the unlocked stacks are exactly the merged multiset of the unlocked input
        let pool: Vec<ItemStack> = (0..SLOTS).filter(|&i| lay.slots[i].state != SlotState::Locked).filter_map(|i| inv[i].as_ref().map(ItemStack::copy)).collect();
        let want = canon(merged_multiset(&pool).into_iter());
        let got = canon((0..SLOTS).filter(|&i| lay.slots[i].state != SlotState::Locked).filter_map(|i| r.target[i].as_ref().map(ItemStack::copy)));
        assert_eq!(got, want, "case {case}: not a permutation of the merged stacks");
        // a slot filled by its rule holds a stack that the rule matches
        for i in 0..SLOTS {
            if let Some(p) = r.rule_pass[i] {
                let rule = &lay.slots[i].rules()[p];
                assert!(rule.matches(r.target[i].as_ref().unwrap()), "case {case} slot {i} rule {rule:?}");
            }
            // Keep Empty slots are empty unless the overflow reached them
            if lay.slots[i].state == SlotState::KeepEmpty && r.target[i].is_some() {
                assert!(r.overflow > 0, "case {case}: keep empty slot {i} got a stack without overflow");
            }
        }
        // determinism
        let again = resolve(&inv, &lay, &o);
        assert_eq!(
            r.target.iter().map(|s| s.as_ref().map(|s| (s.id, s.size, s.metadata))).collect::<Vec<_>>(),
            again.target.iter().map(|s| s.as_ref().map(|s| (s.id, s.size, s.metadata))).collect::<Vec<_>>()
        );
        // resolving the result again changes nothing (no clicks wasted on a second press)
        let r2 = resolve(&r.target, &lay, &o);
        if r.target.iter().zip(&r2.target).all(|(a, b)| a.as_ref().map(|s| (s.id, s.size, s.metadata)) == b.as_ref().map(|s| (s.id, s.size, s.metadata))) {
            stable += 1;
        }
    }
    eprintln!("stable on a second resolve: {stable} of 3000");
    assert!(stable > 2400, "a second press should rarely change the arrangement: {stable}");
}

// ---------------------------------------------------------------- presets

#[test]
fn presets_are_valid_and_resolve() {
    let all = presets();
    assert_eq!(all.iter().map(|p| p.0).collect::<Vec<_>>(), PRESET_NAMES.to_vec());
    assert!(preset("Standard").unwrap().is_empty());
    assert!(preset("Nope").is_none());
    for (name, l) in &all {
        assert_eq!(l.slots.len(), SLOTS, "{name}");
        assert!(l.slots.iter().all(|s| s.rules().len() <= 3));
    }
    let fighter = preset("Fighter").unwrap();
    assert_eq!(fighter.slots[0].rules(), &[Rule::tool(ToolType::Sword)]);
    assert_eq!(fighter.slots[8].rules(), &[Rule::Item { id: 50, meta: 0 }]);
    let miner = preset("Miner").unwrap();
    assert_eq!(miner.slots[0].rules(), &[Rule::tool_preferring(ToolType::Pickaxe, Prefer::Fortune)]);
    assert_eq!(miner.slots[1].rules(), &[Rule::tool_preferring(ToolType::Pickaxe, Prefer::SilkTouch)]);
    // Builder: five Building Block slots
    let builder = preset("Builder").unwrap();
    assert_eq!((3..8).filter(|&i| builder.slots[i].rules() == [Rule::BuildingBlock]).count(), 5);
    // a miner's inventory: the Fortune and the Silk Touch pickaxe go to h1 / h2, the torches to h8
    let inv = inv_of(&[
        (20, ench(tool(257, 0), 35, 2)),
        (21, ench(tool(278, 0), 33, 1)),
        (22, tool(277, 0)),
        (23, st(50, 30, 0)),
        (24, st(364, 5, 0)),
        (25, st(326, 1, 0)),
    ]);
    let r = resolve(&inv, &miner, &Options::default());
    assert_eq!(ids_at(&r.target, &["h1", "h2", "h3", "h8", "h9", "m27"]), vec![Some(257), Some(278), Some(277), Some(50), Some(364), Some(326)]);
}

// ---------------------------------------------------------------- the file

fn sample_file() -> SortingFile {
    let mut f = SortingFile::default();
    let p = f.player_mut("Steve");
    let mut miner = layout_of(&[
        ("h1", vec![Rule::tool_preferring(ToolType::Pickaxe, Prefer::Fortune)]),
        ("h2", vec![Rule::tool_preferring(ToolType::Pickaxe, Prefer::SilkTouch)]),
        ("h3", vec![Rule::tool(ToolType::Shovel), Rule::tool(ToolType::Axe)]),
        ("h8", vec![Rule::Item { id: 50, meta: 0 }]),
        ("h9", vec![Rule::Food]),
        ("m5", vec![Rule::ItemType { id: 326 }, Rule::Item { id: 351, meta: 15 }, Rule::BuildingBlock]),
        ("m6", vec![Rule::Tool { tool: ToolType::Sword, pick: Pick::MostWorn, prefer: Prefer::Looting }]),
        ("m7", vec![Rule::group("food").unwrap()]),
    ]);
    miner.set_state(parse_slot_name("m27").unwrap(), SlotState::KeepEmpty).unwrap();
    miner.set_state(parse_slot_name("m1").unwrap(), SlotState::Locked).unwrap();
    miner.set_kept(0, true).unwrap();
    miner.set_kept(parse_slot_name("m3").unwrap(), true).unwrap();
    p.set_layout("Miner", miner);
    let stone = group_index("building: stone").unwrap();
    let cobble = subgroup_index(stone, "cobblestone").unwrap();
    p.set_layout("Builder \"Pro\" \\ x", layout_of(&[("h4", vec![Rule::BuildingBlock, Rule::Category { group: stone, subgroup: Some(cobble) }])]));
    p.select("world-New_World", "Miner");
    p.select("server-play.example.net_25565", "Builder \"Pro\" \\ x");
    p.current = Some("Miner".into());
    p.extra.push("chest world-New_World 0 120 64 -30 54 = 0:4:0 1:4:0".into());
    f.player_mut("Alex");
    f
}

#[test]
fn file_round_trips() {
    let f = sample_file();
    let text = f.to_text();
    assert!(text.starts_with("# Rust inventory sorting (format 1)."));
    assert!(text.contains("\n    h1 = tool pickaxe best prefer=fortune\n"), "{text}");
    assert!(text.contains("    h3 = tool shovel best ; tool axe best\n"));
    assert!(text.contains("    h8 = item 50:0\n"));
    assert!(text.contains("    m27 = keep_empty\n"));
    assert!(text.contains("    m1 = locked\n"));
    assert!(text.contains("    kept = h1 m3\n"));
    assert!(text.contains("  use world-New_World = \"Miner\"\n"));
    assert!(text.contains("  chest world-New_World 0 120 64 -30 54 = 0:4:0 1:4:0\n"));
    let parsed = SortingFile::parse(&text);
    assert!(parsed.problems.is_empty(), "{:?}", parsed.problems);
    assert!(!parsed.newer);
    assert_eq!(parsed.file, f);
    assert_eq!(parsed.file.to_text(), text, "writing what was read gives the same text");
}

#[test]
fn every_rule_kind_round_trips_through_text() {
    for t in ToolType::ALL {
        for pick in [Pick::Best, Pick::MostWorn] {
            for pr in Prefer::ALL.iter().copied().filter(|p| p.applies_to(t)) {
                let mut one = SortingFile::default();
                let mut single = Layout::empty();
                single.set_rules(0, vec![Rule::Tool { tool: t, pick, prefer: pr }]).unwrap();
                one.player_mut("T").set_layout("L", single.clone());
                let back = SortingFile::parse(&one.to_text());
                assert!(back.problems.is_empty(), "{:?}", back.problems);
                assert_eq!(back.file.player("T").unwrap().layout("L").unwrap(), &single);
            }
        }
    }
    let mut p = SortingFile::default();
    // every category of the table
    let mut single = Layout::empty();
    for g in 0..GROUPS.len() as u8 {
        single.set_rules(0, vec![Rule::Category { group: g, subgroup: None }]).unwrap();
        p.player_mut("T").set_layout("G", single.clone());
        let back = SortingFile::parse(&p.to_text());
        assert!(back.problems.is_empty(), "{:?}", back.problems);
        assert_eq!(back.file.player("T").unwrap().layout("G").unwrap(), &single);
    }
    for (i, s) in SUBGROUPS.iter().enumerate() {
        single.set_rules(0, vec![Rule::Category { group: s.group, subgroup: Some(i as u8) }]).unwrap();
        p.player_mut("T").set_layout("S", single.clone());
        let back = SortingFile::parse(&p.to_text());
        assert!(back.problems.is_empty(), "{} {:?}", s.name, back.problems);
        assert_eq!(back.file.player("T").unwrap().layout("S").unwrap(), &single, "{}", s.name);
    }
    // all presets
    let mut f = SortingFile::default();
    for (n, l) in presets() {
        f.player_mut("P").set_layout(n, l);
    }
    assert_eq!(SortingFile::parse(&f.to_text()).file, f);
}

#[test]
fn bad_lines_are_reported_once_and_unknown_lines_are_kept() {
    let text = "\
# Rust inventory sorting (format 1). Written by the game.
future_setting 7
player Steve
  current \"Miner\"
  layout \"Miner\"
    h1 = tool banana best
    h2 = tool pickaxe best prefer=looting
    h3 = item 50
    h4 = tool shovel best
    m28 = food best
    h5 = food best ; food best ; food best ; food best
    h6 = category \"no such group\"
  use world-A = \"Miner\" extra
  chest world-A ender = 0:264:0
  mystery thing
";
    let p = SortingFile::parse(text);
    let lines: Vec<usize> = p.problems.iter().map(|x| x.line).collect();
    assert_eq!(lines, vec![6, 7, 8, 10, 11, 12, 13], "{:?}", p.problems);
    assert!(!p.newer);
    let steve = p.file.player("Steve").unwrap();
    // the good line survived
    assert_eq!(steve.layout("Miner").unwrap().slots[3].rules(), &[Rule::tool(ToolType::Shovel)]);
    assert_eq!(p.file.preamble, vec!["future_setting 7".to_string()]);
    assert!(steve.extra.contains(&"chest world-A ender = 0:264:0".to_string()));
    assert!(steve.extra.contains(&"mystery thing".to_string()));
    assert!(steve.extra.contains(&"# unparsed: h1 = tool banana best".to_string()));
    // writing and reading again reports nothing, and keeps everything
    let again = SortingFile::parse(&p.file.to_text());
    assert!(again.problems.is_empty(), "{:?}", again.problems);
    assert_eq!(again.file, p.file);
}

#[test]
fn a_newer_format_is_read_but_not_written() {
    let p = SortingFile::parse("# Rust inventory sorting (format 2). Written by a later game.\nplayer Steve\n  current \"A\"\n  teleport = 5\n");
    assert!(p.newer);
    assert_eq!(p.file.format, 2);
    assert!(!p.file.can_write());
    assert_eq!(p.file.player("Steve").unwrap().current.as_deref(), Some("A"));
    assert!(p.file.player("Steve").unwrap().extra.contains(&"teleport = 5".to_string()));
    // our own files and header-less files are writable
    assert_eq!(SortingFile::default().format, FORMAT);
    assert!(SortingFile::default().can_write());
    let headerless = SortingFile::parse("player Steve\n");
    assert!(headerless.file.can_write() && headerless.problems.is_empty() && !headerless.newer);
    assert!(SortingFile::parse("").file.players.is_empty());
}

#[test]
fn the_layout_for_a_scope_follows_design_5_4() {
    let mut f = sample_file();
    let steve = f.player_mut("Steve");
    assert_eq!(steve.active("world-New_World").0, "Miner");
    assert_eq!(steve.active("server-play.example.net_25565").0, "Builder \"Pro\" \\ x");
    // a new scope uses the last chosen layout
    assert_eq!(steve.active("world-Other").0, "Miner");
    steve.select("world-Other", "Builder \"Pro\" \\ x");
    assert_eq!(steve.current.as_deref(), Some("Builder \"Pro\" \\ x"));
    assert_eq!(steve.active("world-New_World").0, "Miner", "the other scope keeps its own");
    // a new player starts on Standard; a preset name without a stored layout resolves to the preset
    let (n, l) = f.player_mut("Fresh").active("world-X");
    assert_eq!((n.as_str(), l.is_empty()), ("Standard", true));
    let fresh = f.player_mut("Fresh");
    fresh.select("world-X", "Fighter");
    assert_eq!(fresh.active("world-X").1, preset("Fighter").unwrap());
    // deleting the used layout falls back
    let steve = f.player_mut("Steve");
    steve.remove_layout("Miner");
    assert_eq!(steve.layout("Miner"), None);
    assert!(steve.uses.iter().all(|u| u.1 != "Miner"));
    assert_eq!(steve.active("world-New_World").0, "Builder \"Pro\" \\ x", "the last chosen layout");
    steve.current = None;
    assert_eq!(steve.active("world-New_World").0, "Standard");
}

#[test]
fn slot_names_and_limits() {
    for i in 0..SLOTS {
        assert_eq!(parse_slot_name(&slot_name(i)), Some(i));
    }
    assert_eq!(slot_name(0), "h1");
    assert_eq!(slot_name(8), "h9");
    assert_eq!(slot_name(9), "m1");
    assert_eq!(slot_name(35), "m27");
    for bad in ["h0", "h10", "m0", "m28", "x1", "h", "", "h01", "h+1", "m 1"] {
        assert_eq!(parse_slot_name(bad), None, "{bad}");
    }
    let mut l = Layout::empty();
    assert_eq!(l.set_rules(0, vec![Rule::Food; 4]), Err(LayoutError::TooManyRules));
    assert_eq!(l.set_rules(36, vec![]), Err(LayoutError::NoSuchSlot));
    assert_eq!(l.set_kept(36, true), Err(LayoutError::NoSuchSlot));
    assert!(l.set_rules(0, vec![Rule::Food; 3]).is_ok());
}
