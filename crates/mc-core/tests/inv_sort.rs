//! EXT-SORT-1: the groups table, the sort key and the chest layouts (design `docs/extensions/inventory-sorting-design.md`
//! 3 and 6, tests 14.1). Pure functions, no oracle golden: the order is the extension's own.

use std::collections::BTreeMap;

use mc_core::enchant::add_enchantment;
use mc_core::inv_sort::groups_table::{GROUPS, ROWS, SUBGROUPS, WILDCARD};
use mc_core::inv_sort::key::lookup;
use mc_core::inv_sort::{layout, layout_targets, max_stack, merged_multiset, sort_key, GroupLevel, Grid, Kind, Order};
use mc_core::item::ItemStack;
use mc_core::item_table::ITEMS;
use mc_core::nbt::{Nbt, NbtCompound};
use mc_jvm::JavaRandom;

const CSV: &str = include_str!("../../../docs/extensions/inventory-sorting/groups.csv");

struct CsvRow {
    id: i32,
    meta: i32,
    group: String,
    subgroup: String,
    order: u16,
}

fn split_csv_line(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, quoted) {
            ('"', true) if chars.peek() == Some(&'"') => {
                cur.push('"');
                chars.next();
            }
            ('"', _) => quoted = !quoted,
            (',', false) => out.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    out.push(cur);
    out
}

fn csv_rows() -> Vec<CsvRow> {
    CSV.lines()
        .skip(1)
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let f = split_csv_line(l);
            assert_eq!(f.len(), 7, "{l}");
            CsvRow {
                id: f[0].parse().unwrap(),
                meta: if f[1] == "*" { WILDCARD } else { f[1].parse().unwrap() },
                group: f[3].clone(),
                subgroup: f[4].clone(),
                order: f[5].parse().unwrap(),
            }
        })
        .collect()
}

fn st(id: i32, meta: i32, size: i32) -> ItemStack {
    ItemStack::new(id, size, meta)
}

#[test]
fn table_matches_the_csv() {
    let rows = csv_rows();
    assert_eq!(rows.len(), ROWS.len());
    assert_eq!(rows.len(), 525);
    for r in &rows {
        let t = ROWS.iter().find(|t| t.id == r.id && t.meta == r.meta).unwrap_or_else(|| panic!("row {}/{} missing", r.id, r.meta));
        assert_eq!(GROUPS[t.group as usize].0, r.group);
        assert_eq!(SUBGROUPS[t.subgroup as usize].name, r.subgroup);
        assert_eq!(t.order, r.order);
    }
    // the groups are in CSV order, every group has its icon (its first CSV row)
    let csv_groups: Vec<&str> = {
        let mut v: Vec<&str> = Vec::new();
        for r in &rows {
            if !v.contains(&r.group.as_str()) {
                v.push(&r.group);
            }
        }
        v
    };
    assert_eq!(GROUPS.iter().map(|g| g.0).collect::<Vec<_>>(), csv_groups);
    assert_eq!(GROUPS.len(), 23);
    for (g, (_, icon)) in GROUPS.iter().enumerate() {
        let first = rows.iter().find(|r| r.group == GROUPS[g].0).unwrap();
        assert_eq!(*icon, (first.id, first.meta));
    }
    // the table is sorted by (id, meta) for the binary search of the lookup
    assert!(ROWS.windows(2).all(|w| (w[0].id, w[0].meta) < (w[1].id, w[1].meta)));
}

#[test]
fn every_registered_item_has_a_key() {
    // mirrors check_sort_groups.py: all 333 registered ids have a row, and metadata 0 is a listed pair
    assert_eq!(ITEMS.len(), 333);
    for p in ITEMS.iter() {
        let e = lookup(p.id, 0).unwrap_or_else(|| panic!("item {} has no row", p.id));
        assert!(e.listed || p.id == 373 || p.id == 383, "item {} meta 0 is not listed", p.id);
        let _ = sort_key(&st(p.id, 0, 1), 0);
        assert!(max_stack(p.id) >= 1);
    }
    // and no row names an unregistered id
    for r in ROWS.iter() {
        assert!(ITEMS.iter().any(|p| p.id == r.id), "row for unregistered id {}", r.id);
    }
}

#[test]
fn key_order_over_all_rows_is_the_csv_order() {
    let rows = csv_rows();
    // the CSV is in group order, then order_in_group: check it, then sort a scrambled copy by the key
    let group_pos = |g: &str| GROUPS.iter().position(|x| x.0 == g).unwrap();
    for w in rows.windows(2) {
        assert!((group_pos(&w[0].group), w[0].order) < (group_pos(&w[1].group), w[1].order));
    }
    let mut items: Vec<(usize, ItemStack)> =
        rows.iter().enumerate().map(|(i, r)| (i, st(r.id, if r.meta == WILDCARD { 0 } else { r.meta }, 1))).collect();
    let rnd = JavaRandom::new(7);
    for i in (1..items.len()).rev() {
        items.swap(i, rnd.next_int_bounded(i as i32 + 1) as usize);
    }
    let mut keyed: Vec<_> = items.iter().enumerate().map(|(slot, (csv, s))| (sort_key(s, slot), *csv)).collect();
    keyed.sort();
    let got: Vec<usize> = keyed.iter().map(|k| k.1).collect();
    assert_eq!(got, (0..rows.len()).collect::<Vec<_>>());
}

#[test]
fn unlisted_metas_sort_after_the_listed_rows_of_their_id() {
    // stone bricks 98 lists metas 0..3; meta 4 is not listed
    let e = lookup(98, 4).unwrap();
    assert!(!e.listed);
    let last = lookup(98, 3).unwrap();
    assert_eq!((e.group, e.order), (last.group, last.order));
    let mut v = [st(98, 7, 1), st(98, 4, 1), st(98, 3, 1), st(98, 0, 1)];
    let rnd = JavaRandom::new(1);
    v.swap(0, rnd.next_int_bounded(4) as usize);
    let mut keyed: Vec<_> = v.iter().enumerate().map(|(i, s)| (sort_key(s, i), s.metadata)).collect();
    keyed.sort();
    assert_eq!(keyed.iter().map(|k| k.1).collect::<Vec<_>>(), vec![0, 3, 4, 7]);
    // an explicit meta wins over nothing else: a wildcard row answers every meta as listed
    assert!(lookup(1, 9).unwrap().listed);
    // an id outside the table sorts after every group, by id
    assert!(lookup(9999, 0).is_none());
    let k = sort_key(&st(9999, 0, 1), 0);
    let last = csv_rows().pop().unwrap();
    assert!(k > sort_key(&st(last.id, last.meta.max(0), 1), 0));
}

#[test]
fn key_is_a_total_deterministic_order() {
    let rows = csv_rows();
    let rnd = JavaRandom::new(42);
    let mut stacks: Vec<ItemStack> = (0..300)
        .map(|_| {
            let r = &rows[rnd.next_int_bounded(rows.len() as i32) as usize];
            let mut s = st(r.id, if r.meta == WILDCARD { rnd.next_int_bounded(3) } else { r.meta }, 1 + rnd.next_int_bounded(max_stack(r.id)));
            match rnd.next_int_bounded(6) {
                0 => add_enchantment(&mut s, rnd.next_int_bounded(22), 1 + rnd.next_int_bounded(3)),
                1 => s.nbt = Some(NbtCompound::new()),
                _ => {}
            }
            s
        })
        .collect();
    stacks.push(stacks[0].copy());
    let keys: Vec<_> = stacks.iter().enumerate().map(|(i, s)| sort_key(s, i)).collect();
    // total: any two distinct slots differ, and the order is antisymmetric and transitive on a sort
    for i in 0..keys.len() {
        for j in 0..keys.len() {
            assert_eq!(i == j, keys[i] == keys[j]);
            assert_eq!(keys[i].cmp(&keys[j]), keys[j].cmp(&keys[i]).reverse());
        }
    }
    let sorted = |ks: &[mc_core::inv_sort::SortKey]| {
        let mut v: Vec<usize> = (0..ks.len()).collect();
        v.sort_by(|a, b| ks[*a].cmp(&ks[*b]));
        v
    };
    let a = sorted(&keys);
    let mut rev = keys.clone();
    rev.reverse();
    // sorting twice, and sorting a reversed list of equal-but-for-slot stacks, gives the same stack order
    assert_eq!(a, sorted(&keys));
    let b: Vec<usize> = sorted(&rev).iter().map(|i| keys.len() - 1 - i).collect();
    let kinds = |v: &[usize]| v.iter().map(|i| (stacks[*i].id, stacks[*i].metadata, stacks[*i].size)).collect::<Vec<_>>();
    assert_eq!(kinds(&a), kinds(&b));
}

#[test]
fn key_tie_breaks_follow_the_design() {
    // damage before enchantments before name, larger stacks first, then the slot. A leather cap: tools have a
    // quality rank (EXT-SORT-5) that puts the more enchanted one ahead of the enchantment key
    let plain = st(298, 0, 1);
    let worn = st(298, 40, 1);
    let mut ench = st(298, 0, 1);
    add_enchantment(&mut ench, 32, 3);
    let mut named = st(298, 0, 1);
    let mut display = NbtCompound::new();
    display.put("Name", Nbt::String("Zed".into()));
    let mut tag = NbtCompound::new();
    tag.put("display", Nbt::Compound(display));
    named.nbt = Some(tag);
    let set = [worn, named, ench, plain];
    let mut keyed: Vec<_> = set.iter().enumerate().map(|(i, s)| (sort_key(s, i), i)).collect();
    keyed.sort();
    // plain (no tag), named ("display" tag: empty enchantments, so before ench), ench, worn (damage 40)
    assert_eq!(keyed.iter().map(|k| k.1).collect::<Vec<_>>(), vec![3, 1, 2, 0]);
    // full stacks before the partial one; equal stacks keep their slot order
    let a = sort_key(&st(4, 0, 64), 5);
    let b = sort_key(&st(4, 0, 10), 1);
    let c = sort_key(&st(4, 0, 64), 2);
    assert!(a > c && c < b && a < b);
}

#[test]
fn kind_equality_is_vanillas() {
    let mut a = st(276, 0, 1);
    let mut b = st(276, 0, 1);
    assert_eq!(Kind::of(&a), Kind::of(&b));
    add_enchantment(&mut a, 16, 2);
    assert_ne!(Kind::of(&a), Kind::of(&b));
    add_enchantment(&mut b, 16, 2);
    assert_eq!(Kind::of(&a), Kind::of(&b));
    // key order of the compound does not matter, a tag differs from no tag, an empty tag from none
    let mut t1 = NbtCompound::new();
    t1.put("a", Nbt::Int(1));
    t1.put("b", Nbt::Int(2));
    let mut t2 = NbtCompound::new();
    t2.put("b", Nbt::Int(2));
    t2.put("a", Nbt::Int(1));
    let (mut x, mut y, mut z, mut w) = (st(1, 0, 1), st(1, 0, 1), st(1, 0, 1), st(1, 0, 1));
    x.nbt = Some(t1);
    y.nbt = Some(t2);
    w.nbt = Some(NbtCompound::new());
    assert_eq!(Kind::of(&x), Kind::of(&y));
    assert_ne!(Kind::of(&x), Kind::of(&z));
    assert_ne!(Kind::of(&w), Kind::of(&z));
    z.metadata = 1;
    assert_ne!(Kind::of(&z), Kind::of(&st(1, 0, 1)));
    // it agrees with the port's ItemStack.matchesNbt
    for (p, q) in [(&x, &y), (&x, &z), (&w, &z), (&a, &b)] {
        let same = p.id == q.id
            && p.metadata == q.metadata
            && mc_core::world::World::item_nbt_matches(p.nbt.as_ref(), q.nbt.as_ref());
        assert_eq!(same, Kind::of(p) == Kind::of(q));
    }
}

#[test]
fn merged_multiset_keeps_totals() {
    let stacks = vec![st(4, 0, 40), st(1, 0, 10), st(4, 0, 40), st(1, 0, 54), st(257, 0, 1), st(257, 0, 1), st(332, 0, 9), st(332, 0, 10)];
    let m = merged_multiset(&stacks);
    let sizes: Vec<(i32, i32)> = m.iter().map(|s| (s.id, s.size)).collect();
    // cobble 80 -> 64 + 16; stone 64 -> 64; two pickaxes stay two; snowballs (16) 19 -> 16 + 3
    assert_eq!(sizes, vec![(4, 64), (4, 16), (1, 64), (257, 1), (257, 1), (332, 16), (332, 3)]);
    assert!(merged_multiset(&[]).is_empty());
}

// ---------------------------------------------------------------------------------------------------------------------
// layouts

fn letter(stack: &Option<ItemStack>) -> char {
    let Some(s) = stack else { return '.' };
    let g = lookup(s.id, s.metadata).unwrap().group as usize;
    match GROUPS[g].0 {
        "building: stone" => 'S',
        "wood" => 'W',
        "redstone" => 'R',
        "tools" => 'T',
        "food" => 'F',
        "weapons" => 'X',
        "armour" => 'A',
        "dyes" => 'D',
        other => panic!("no letter for {other}"),
    }
}

fn render(slots: &[Option<ItemStack>], w: usize) -> String {
    slots
        .chunks(w)
        .map(|row| row.iter().map(|s| letter(s).to_string()).collect::<Vec<_>>().join(" "))
        .collect::<Vec<_>>()
        .join("\n")
}

/// `n` distinct kinds of a letter's group.
fn of(letter: char, n: usize) -> Vec<ItemStack> {
    let pool: &[(i32, i32)] = match letter {
        'S' => &[(1, 0), (4, 0), (98, 0), (98, 1)],
        'W' => &[(17, 0), (5, 0), (53, 0), (17, 1), (5, 1)],
        'R' => &[(331, 0), (69, 0), (76, 0), (356, 0)],
        'T' => &[(257, 0), (258, 0)],
        'F' => &[(364, 0), (297, 0), (260, 0)],
        _ => panic!(),
    };
    assert!(n <= pool.len());
    pool[..n].iter().map(|&(id, meta)| st(id, meta, 1)).collect()
}

/// The stacks of the design's example (S 3, W 5, R 4, T 2, F 3), scrambled into `len` slots.
fn example(len: usize) -> Vec<Option<ItemStack>> {
    let mut all: Vec<ItemStack> = [('S', 3), ('W', 5), ('R', 4), ('T', 2), ('F', 3)].iter().flat_map(|&(c, n)| of(c, n)).collect();
    all.reverse();
    let mut slots: Vec<Option<ItemStack>> = vec![None; len];
    for (i, s) in all.into_iter().enumerate() {
        slots[(i * 7 + 3) % len] = Some(s);
    }
    slots
}

#[test]
fn design_example_27_slots_every_order() {
    let grid = Grid::chest(3);
    let inv = example(27);
    let rows = "S S S W W W W W R\nR R R T T F F F .\n. . . . . . . . .";
    let cols = "S W W R T F . . .\nS W W R T F . . .\nS W R R F . . . .";
    let groups = "S S S . W W W W W\nR R R R . T T . .\nF F F . . . . . .";
    let gcols = "S W W R R T F . .\nS W W R . T F . .\nS W . R . . F . .";
    assert_eq!(render(&layout(&inv, &grid, Order::Rows), 9), rows);
    assert_eq!(render(&layout(&inv, &grid, Order::Columns), 9), cols);
    assert_eq!(render(&layout(&inv, &grid, Order::Groups), 9), groups);
    assert_eq!(render(&layout(&inv, &grid, Order::GroupColumns), 9), gcols);
    let t = layout_targets(&inv, &grid, Order::Groups);
    assert_eq!((t.fit.unwrap().level, t.fit.unwrap().merges), (GroupLevel::L1, 0));
    let t = layout_targets(&inv, &grid, Order::GroupColumns);
    assert_eq!((t.fit.unwrap().level, t.fit.unwrap().merges), (GroupLevel::L0, 0));
    assert!(layout_targets(&inv, &grid, Order::Rows).fit.is_none());
}

#[test]
fn design_example_54_slots() {
    let grid = Grid::chest(6);
    let inv = example(54);
    let groups = "S S S . . . . . .\nW W W W W . . . .\nR R R R . . . . .\nT T . . . . . . .\nF F F . . . . . .\n. . . . . . . . .";
    assert_eq!(render(&layout(&inv, &grid, Order::Groups), 9), groups);
    assert_eq!(layout_targets(&inv, &grid, Order::Groups).fit.unwrap().level, GroupLevel::L0);
    let rows = "S S S W W W W W R\nR R R T T F F F .";
    assert!(render(&layout(&inv, &grid, Order::Rows), 9).starts_with(rows));
    // group columns: 5 groups need 3 + 1 + 1 + 1 + 1 ... columns of 6 rows: S 3, W 5, R 4, T 2, F 3 in one column each
    let gcols = "S W R T F . . . .\nS W R T F . . . .\nS W R . F . . . .\n. W R . . . . . .\n. W . . . . . . .\n. . . . . . . . .";
    assert_eq!(render(&layout(&inv, &grid, Order::GroupColumns), 9), gcols);
}

#[test]
fn group_levels_l0_l1_l2_l3_are_reached() {
    // L0: three groups of three stacks, one row each
    let mut inv = vec![None; 27];
    let mut all: Vec<ItemStack> = of('S', 3);
    all.extend(of('W', 3));
    all.extend(of('F', 3));
    for (i, s) in all.into_iter().enumerate() {
        inv[26 - i] = Some(s);
    }
    let g = Grid::chest(3);
    assert_eq!(render(&layout(&inv, &g, Order::Groups), 9), "S S S . . . . . .\nW W W . . . . . .\nF F F . . . . . .");
    assert_eq!(layout_targets(&inv, &g, Order::Groups).fit.unwrap().level, GroupLevel::L0);

    // L2: 9 x 2 with groups of 4, 5, 4, 4: no room for a gap, but each group fits in the rest of its row
    let mut v = of('S', 4);
    v.extend(of('W', 5));
    v.extend(of('R', 4));
    v.extend(of('F', 3));
    v.push(st(364, 1, 1)); // a fourth food stack: an unlisted meta of the steak, in the food group
    let inv: Vec<Option<ItemStack>> = v.into_iter().map(Some).chain(std::iter::once(None)).collect();
    let g = Grid::new(9, 2);
    let t = layout_targets(&inv, &g, Order::Groups);
    assert_eq!((t.fit.unwrap().level, t.fit.unwrap().merges), (GroupLevel::L2, 0));
    assert_eq!(render(&layout(&inv, &g, Order::Groups), 9), "S S S S W W W W W\nR R R R F F F F .");

    // L3 after merges: 4 x 2 with S 3, W 3, R 2 (L0..L2 fail; merging W + R, the smallest pair, still fails; then one region)
    let mut v = of('S', 3);
    v.extend(of('W', 3));
    v.extend(of('R', 2));
    let inv: Vec<Option<ItemStack>> = v.into_iter().rev().map(Some).collect();
    let t = layout_targets(&inv, &Grid::new(4, 2), Order::Groups);
    assert_eq!((t.fit.unwrap().level, t.fit.unwrap().merges), (GroupLevel::L3, 2));
    assert_eq!(render(&layout(&inv, &Grid::new(4, 2), Order::Groups), 4), "S S S W
W W R R");

    // 3 x 3 with four groups of two: one merge (S + W) and L2 fit
    let mut v = vec![];
    for c in ['S', 'W', 'R', 'F'] {
        v.extend(of(c, 2));
    }
    let inv: Vec<Option<ItemStack>> = v.into_iter().rev().map(Some).chain(std::iter::once(None)).collect();
    let g = Grid::for_slots(9).unwrap();
    let t = layout_targets(&inv, &g, Order::Groups);
    assert_eq!((t.fit.unwrap().level, t.fit.unwrap().merges), (GroupLevel::L2, 1));
    assert_eq!(render(&layout(&inv, &g, Order::Groups), 3), "S S W
W R R
F F .");

    // S 2, W 1, R 3 in 3 x 3: one group per row (L0)
    let mut v = of('S', 2);
    v.extend(of('W', 1));
    v.extend(of('R', 3));
    let inv: Vec<Option<ItemStack>> = v.into_iter().map(Some).chain(std::iter::repeat_n(None, 3)).collect();
    let t = layout_targets(&inv, &g, Order::Groups);
    assert_eq!(t.fit.unwrap().level, GroupLevel::L0);
    assert_eq!(render(&layout(&inv, &g, Order::Groups), 3), "S S .
W . .
R R R");
}

#[test]
fn one_merge_when_space_is_tight() {
    // 3 x 2 with S 2, W 2, R 2: L0, L1 and L2 all fail (a pair never fits in the 1 cell left of a row). Merging S and
    // W (the first pair with the fewest stacks) gives 4 + 2, and L2 then fits.
    let mut v = of('S', 2);
    v.extend(of('W', 2));
    v.extend(of('R', 2));
    let inv: Vec<Option<ItemStack>> = v.into_iter().rev().map(Some).collect();
    let g = Grid::new(3, 2);
    let t = layout_targets(&inv, &g, Order::Groups);
    assert_eq!((t.fit.unwrap().level, t.fit.unwrap().merges), (GroupLevel::L2, 1));
    assert_eq!(render(&layout(&inv, &g, Order::Groups), 3), "S S W
W R R");
}

#[test]
fn small_containers_and_masks() {
    let hopper_horse = || Grid::for_slots(15).unwrap();
    // hopper 5 x 1: S S W F, L0 and L1 fail, L2 fits
    let mut v = of('S', 2);
    v.extend(of('W', 1));
    v.extend(of('F', 1));
    v.reverse();
    let inv: Vec<Option<ItemStack>> = v.into_iter().map(Some).chain(std::iter::once(None)).collect();
    let hopper = Grid::for_slots(5).unwrap();
    assert_eq!((hopper.w, hopper.h), (5, 1));
    assert_eq!(render(&layout(&inv, &hopper, Order::Groups), 5), "S S W F .");
    assert_eq!(layout_targets(&inv, &hopper, Order::Groups).fit.unwrap().level, GroupLevel::L2);
    // the horse chest 5 x 3 and the other sizes of the whitelist
    assert_eq!(Grid::for_slots(15), Some(Grid::new(5, 3)));
    assert_eq!(Grid::for_slots(54).unwrap().len(), 54);
    assert_eq!(Grid::for_slots(9), Some(Grid::new(3, 3)));
    assert_eq!(Grid::for_slots(7), None);
    let mut v = of('S', 2);
    v.extend(of('W', 3));
    v.extend(of('R', 3));
    v.extend(of('F', 2));
    let inv: Vec<Option<ItemStack>> = v.into_iter().rev().map(Some).chain(std::iter::repeat_n(None, 5)).collect();
    let r = layout(&inv, &hopper_horse(), Order::Columns);
    assert_eq!(render(&r, 5), "S W R F .\nS W R . .\nW R F . .");
    // a masked 3 x 3 (the middle cell and the last are unusable): Rows skips them, the layout never uses them
    let mask = vec![true, true, true, true, false, true, true, true, false];
    let g = Grid::masked(3, 3, mask);
    assert_eq!(g.cells(), 7);
    let mut v = of('S', 3);
    v.extend(of('F', 3));
    let inv: Vec<Option<ItemStack>> = v.into_iter().rev().map(Some).chain(std::iter::repeat_n(None, 3)).collect();
    assert_eq!(render(&layout(&inv, &g, Order::Rows), 3), "S S S\nF . F\nF . .");
}

// ---------------------------------------------------------------------------------------------------------------------
// properties

fn multiset(slots: &[Option<ItemStack>]) -> BTreeMap<(Kind, i32), usize> {
    let mut m = BTreeMap::new();
    for s in slots.iter().flatten().filter(|s| s.size > 0) {
        *m.entry((Kind::of(s), s.size)).or_insert(0) += 1;
    }
    m
}

#[test]
fn layouts_are_permutations_of_their_input() {
    let rows = csv_rows();
    let rnd = JavaRandom::new(20261025);
    let orders = [Order::Rows, Order::Columns, Order::Groups, Order::GroupColumns];
    let mut reached = [false; 4];
    for case in 0..3000 {
        let (w, h) = [(9, 3), (9, 6), (3, 3), (5, 1), (5, 3), (9, 4), (1, 7)][rnd.next_int_bounded(7) as usize];
        let mask: Option<Vec<bool>> = (rnd.next_int_bounded(3) == 0).then(|| (0..w * h).map(|_| rnd.next_int_bounded(4) != 0).collect());
        let grid = match mask {
            Some(m) => Grid::masked(w, h, m),
            None => Grid::new(w, h),
        };
        let usable: Vec<usize> = (0..w * h).filter(|&i| grid.mask.as_ref().is_none_or(|m| m[i])).collect();
        let n = rnd.next_int_bounded(usable.len() as i32 + 1) as usize;
        let mut inv: Vec<Option<ItemStack>> = vec![None; w * h];
        let mut free = usable.clone();
        for _ in 0..n {
            let slot = free.remove(rnd.next_int_bounded(free.len() as i32) as usize);
            let r = &rows[rnd.next_int_bounded(rows.len() as i32) as usize];
            let meta = if r.meta == WILDCARD { 0 } else { r.meta };
            let mut s = st(r.id, meta, 1 + rnd.next_int_bounded(max_stack(r.id)));
            if rnd.next_int_bounded(8) == 0 {
                add_enchantment(&mut s, rnd.next_int_bounded(22), 1 + rnd.next_int_bounded(5));
            }
            inv[slot] = Some(s);
        }
        for order in orders {
            let t = layout_targets(&inv, &grid, order);
            let out = layout(&inv, &grid, order);
            assert_eq!(out.len(), w * h, "case {case}");
            // a permutation: the same stacks with the same counts, nothing in a masked cell
            assert_eq!(multiset(&inv), multiset(&out), "case {case} {order:?}");
            for (i, s) in out.iter().enumerate() {
                assert!(s.is_none() || usable.contains(&i), "case {case}: stack in unusable cell {i}");
            }
            // the moves: one per stack, distinct sources and targets, and they build `out`
            assert_eq!(t.moves.len(), n);
            let mut from: Vec<usize> = t.moves.iter().map(|m| m.0).collect();
            let mut to: Vec<usize> = t.moves.iter().map(|m| m.1).collect();
            from.sort_unstable();
            to.sort_unstable();
            from.dedup();
            to.dedup();
            assert_eq!((from.len(), to.len()), (n, n));
            for (f, tt) in &t.moves {
                assert_eq!(Kind::of(inv[*f].as_ref().unwrap()), Kind::of(out[*tt].as_ref().unwrap()));
                assert_eq!(inv[*f].as_ref().unwrap().size, out[*tt].as_ref().unwrap().size);
            }
            // deterministic
            assert_eq!(layout_targets(&inv, &grid, order), t);
            // Rows / Columns: the sorted order, packed to the front
            if matches!(order, Order::Rows | Order::Columns) {
                let sorted: Vec<usize> = t.moves.iter().map(|m| m.0).collect();
                let keys: Vec<_> = sorted.iter().map(|&s| sort_key(inv[s].as_ref().unwrap(), s)).collect();
                assert!(keys.windows(2).all(|w| w[0] < w[1]), "case {case}");
                let mut cells = t.moves.iter().map(|m| m.1).collect::<Vec<_>>();
                let packed = cells.clone();
                cells.sort_by_key(|&c| if order == Order::Rows { (c / w, c % w) } else { (c % w, c / w) });
                assert_eq!(cells, packed, "case {case}");
            }
            if let Some(f) = t.fit {
                reached[f.level as usize] = true;
            }
        }
    }
    assert_eq!(reached, [true; 4], "every group level occurred in the random cases");
}

#[test]
fn group_regions_stay_contiguous_before_merging() {
    // without merges, each group's cells are consecutive in the line order (with at most the L1 gaps between groups)
    let rows = csv_rows();
    let rnd = JavaRandom::new(99);
    for _ in 0..500 {
        let grid = Grid::chest(3 + rnd.next_int_bounded(4) as usize);
        let n = rnd.next_int_bounded(grid.len() as i32 + 1) as usize;
        let mut inv: Vec<Option<ItemStack>> = vec![None; grid.len()];
        let mut free: Vec<usize> = (0..grid.len()).collect();
        for _ in 0..n {
            let slot = free.remove(rnd.next_int_bounded(free.len() as i32) as usize);
            let r = &rows[rnd.next_int_bounded(rows.len() as i32) as usize];
            inv[slot] = Some(st(r.id, if r.meta == WILDCARD { 0 } else { r.meta }, 1));
        }
        let t = layout_targets(&inv, &grid, Order::Groups);
        if t.fit.unwrap().merges > 0 {
            continue;
        }
        // reading order of the targets is the sorted order, and each group's positions are increasing
        let cells: Vec<usize> = t.moves.iter().map(|m| m.1).collect();
        assert!(cells.windows(2).all(|w| w[0] < w[1]));
        // two groups never share a row at L0
        if t.fit.unwrap().level == GroupLevel::L0 {
            for a in 0..t.moves.len() {
                for b in a + 1..t.moves.len() {
                    let ga = lookup(inv[t.moves[a].0].as_ref().unwrap().id, inv[t.moves[a].0].as_ref().unwrap().metadata).unwrap().group;
                    let gb = lookup(inv[t.moves[b].0].as_ref().unwrap().id, inv[t.moves[b].0].as_ref().unwrap().metadata).unwrap().group;
                    if ga != gb {
                        assert_ne!(t.moves[a].1 / 9, t.moves[b].1 / 9);
                    }
                }
            }
        }
    }
}
