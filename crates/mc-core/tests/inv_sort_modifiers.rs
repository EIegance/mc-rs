//! EXT-SORT-7: remembered chests (Ctrl+R), Quick Stack and Restock (Shift+R). Every target is turned into clicks by the planner and the clicks are
//! replayed with `Menu::click` on clones, so each case here is a real chest window with a real end state.

use std::collections::BTreeMap;

use mc_core::inv_sort::store::SortingFile;
use mc_core::inv_sort::{
    layout, layout_remembered, learn, plan, preset, quick_stack, restock, ChestAt, ChestKey, Grid, Kind, Layout, Order, PlanOpts, RankOptions, Rule,
    SlotState,
};
use mc_core::inventory::PlayerInventory;
use mc_core::item::ItemStack;
use mc_core::menu::{slot_of, slot_of_mut, Menu, MenuKind, PlayerMenu};
use mc_core::world::chests::ChestInventory;
use mc_jvm::JavaRandom;

const STONE: i32 = 1;
const DIRT: i32 = 3;
const COBBLE: i32 = 4;
const PLANKS: i32 = 5;
const WOOL: i32 = 35;
const TORCH: i32 = 50;
const IRON_PICK: i32 = 257;
const APPLE: i32 = 260;
const COAL: i32 = 263;
const DIAMOND: i32 = 264;
const BREAD: i32 = 297;
const DIAMOND_PICK: i32 = 278;

fn stack(id: i32, meta: i32, n: i32) -> ItemStack {
    ItemStack::new(id, n, meta)
}

struct Rig {
    inv: PlayerInventory,
    menu: PlayerMenu,
    rows: usize,
}

impl Rig {
    fn new(rows: usize) -> Rig {
        let size = rows * 9;
        let kind = MenuKind::Chest(ChestInventory { parts: vec![], name: if rows == 3 { "container.chest" } else { "container.chestDouble" }, size });
        Rig { inv: PlayerInventory::default(), menu: PlayerMenu::new(kind), rows }
    }

    fn chest(mut self, slot: usize, s: ItemStack) -> Rig {
        *slot_of_mut(&mut self.inv, &mut self.menu, slot).unwrap() = Some(s);
        self
    }

    fn player(mut self, idx: usize, s: ItemStack) -> Rig {
        let w = self.window_slot(idx);
        *slot_of_mut(&mut self.inv, &mut self.menu, w).unwrap() = Some(s);
        self
    }

    fn n(&self) -> usize {
        self.rows * 9
    }

    fn window_slot(&self, idx: usize) -> usize {
        let m = self.menu.main_start();
        if idx < 9 {
            m + 27 + idx
        } else {
            m + idx - 9
        }
    }

    fn grid(&self) -> Grid {
        Grid::chest(self.rows)
    }

    fn chest_stacks(&self) -> Vec<Option<ItemStack>> {
        (0..self.n()).map(|s| slot_of(&self.inv, &self.menu, s).cloned()).collect()
    }

    fn player_stacks(&self) -> Vec<Option<ItemStack>> {
        (0..36).map(|i| slot_of(&self.inv, &self.menu, self.window_slot(i)).cloned()).collect()
    }
}

fn same(a: Option<&ItemStack>, b: Option<&ItemStack>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.id == b.id && a.size == b.size && a.metadata == b.metadata && Kind::of(a) == Kind::of(b),
        _ => false,
    }
}

fn totals(inv: &PlayerInventory, menu: &PlayerMenu) -> BTreeMap<Kind, i64> {
    let mut t = BTreeMap::new();
    for s in (0..menu.slots()).filter_map(|s| slot_of(inv, menu, s)).chain(inv.cursor.as_ref()) {
        *t.entry(Kind::of(s)).or_insert(0) += i64::from(s.size);
    }
    t
}

/// Plans `target` for `section`, replays the clicks and checks the invariants of every sort: the end state is the target, the cursor is empty,
/// nothing outside the section changed, nothing is lost. Returns the window after the clicks and the click count.
fn replay(rig: &Rig, section: &[usize], target: &[Option<ItemStack>]) -> (Rig, usize) {
    let p = plan(&rig.inv, &rig.menu, section, target, &PlanOpts::default()).unwrap_or_else(|e| panic!("the planner refused the target: {e}"));
    let (mut inv, mut menu) = (rig.inv.clone(), rig.menu.clone());
    for st in &p.steps {
        assert!(section.contains(&st.slot), "a click outside the section: {}", st.slot);
        let mut m = Menu { inv: &mut inv, menu: &mut menu, creative: false, events: Vec::new(), world: None };
        m.click(st.slot as i32, st.click_data, st.action);
        assert!(m.events.iter().all(|e| !matches!(e, mc_core::menu::MenuEvent::Drop(_))), "a click dropped an item");
    }
    assert!(inv.cursor.is_none(), "the cursor is empty at the end");
    for (i, &s) in section.iter().enumerate() {
        assert!(same(slot_of(&inv, &menu, s), target[i].as_ref()), "slot {s} is not the target");
    }
    assert_eq!(totals(&rig.inv, &rig.menu), totals(&inv, &menu), "the totals changed");
    for s in 0..menu.slots() {
        if !section.contains(&s) {
            assert!(same(slot_of(&inv, &menu, s), slot_of(&rig.inv, &rig.menu, s)), "slot {s} outside the section changed");
        }
    }
    let rows = rig.rows;
    (Rig { inv, menu, rows }, p.steps.len())
}

fn names(stacks: &[Option<ItemStack>]) -> Vec<Option<(i32, i32, i32)>> {
    stacks.iter().map(|s| s.as_ref().map(|s| (s.id, s.metadata, s.size))).collect()
}

// ---- remembered chests ----

fn key(scope: &str, x: i32) -> ChestKey {
    ChestKey { scope: scope.to_string(), at: ChestAt::Block { dim: 0, x, y: 64, z: -30, slots: 27 } }
}

#[test]
fn remembered_slots_get_their_kind_and_the_rest_follows_the_order() {
    // remembered: slot 0 stone, slot 8 coal, slot 26 diamond
    let mut r = vec![None; 27];
    r[0] = Some((STONE, 0));
    r[8] = Some((COAL, 0));
    r[26] = Some((DIAMOND, 0));
    let stacks = vec![Some(stack(DIRT, 0, 64)), Some(stack(DIAMOND, 0, 3)), Some(stack(STONE, 0, 64)), Some(stack(COAL, 0, 5)), Some(stack(APPLE, 0, 9))];
    let out = layout_remembered(&stacks, &Grid::chest(3), &r, Order::Rows);
    assert_eq!(out[0].as_ref().map(|s| s.id), Some(STONE));
    assert_eq!(out[8].as_ref().map(|s| s.id), Some(COAL));
    assert_eq!(out[26].as_ref().map(|s| s.id), Some(DIAMOND));
    // the two others fill the free cells in reading order: 1 and 2, in sort-key order
    let rest: Vec<i32> = (0..27).filter(|i| ![0, 8, 26].contains(i)).filter_map(|i| out[i].as_ref().map(|s| s.id)).collect();
    let plain = layout(&[Some(stack(DIRT, 0, 64)), Some(stack(APPLE, 0, 9))], &Grid::new(2, 1), Order::Rows);
    assert_eq!(rest, plain.iter().flatten().map(|s| s.id).collect::<Vec<_>>());
    assert!(out[1].is_some() && out[2].is_some() && out[3].is_none(), "the rest takes the first free cells: {:?}", names(&out));
}

#[test]
fn the_largest_stack_of_a_kind_takes_the_first_remembered_slot_of_it() {
    let mut r = vec![None; 27];
    r[3] = Some((COBBLE, 0));
    r[4] = Some((COBBLE, 0));
    let stacks = vec![Some(stack(COBBLE, 0, 10)), Some(stack(COBBLE, 0, 64)), Some(stack(COBBLE, 0, 40))];
    let out = layout_remembered(&stacks, &Grid::chest(3), &r, Order::Rows);
    assert_eq!((out[3].as_ref().map(|s| s.size), out[4].as_ref().map(|s| s.size)), (Some(64), Some(40)));
    // the third stack is laid out on the free cells
    assert_eq!(out.iter().flatten().count(), 3);
    assert_eq!(out[0].as_ref().map(|s| s.size), Some(10));
}

#[test]
fn a_remembered_slot_without_a_stack_stays_empty_unless_the_rest_needs_it() {
    let mut r = vec![None; 9];
    r[0] = Some((DIAMOND, 0));
    r[1] = Some((COAL, 0));
    let grid = Grid::new(3, 3);
    // one stack, plenty of room: cells 0 and 1 stay empty
    let out = layout_remembered(&[Some(stack(DIRT, 0, 64))], &grid, &r, Order::Rows);
    assert!(out[0].is_none() && out[1].is_none() && out[2].is_some(), "{:?}", names(&out));
    // nine stacks (every cell): the reserved cells are given up, last first, and everything fits
    let nine: Vec<Option<ItemStack>> = (0..9).map(|i| Some(stack(PLANKS, i, 1 + i))).collect();
    let out = layout_remembered(&nine, &grid, &r, Order::Rows);
    assert_eq!(out.iter().flatten().count(), 9);
    // seven stacks: the reserved cell with the higher number (1) is given up first, then 0 would be
    let seven: Vec<Option<ItemStack>> = (0..7).map(|i| Some(stack(PLANKS, i, 1 + i))).collect();
    let out = layout_remembered(&seven, &grid, &r, Order::Rows);
    assert_eq!(out.iter().flatten().count(), 7);
    assert!(out[0].is_none() && out[1].is_none(), "both reserved cells hold on while 7 stacks fit in the other 7: {:?}", names(&out));
    let eight: Vec<Option<ItemStack>> = (0..8).map(|i| Some(stack(PLANKS, i, 1 + i))).collect();
    let out = layout_remembered(&eight, &grid, &r, Order::Rows);
    assert!(out[0].is_none() && out[1].is_some(), "the last reserved cell is given up first: {:?}", names(&out));
}

#[test]
fn a_damageable_item_matches_its_remembered_slot_at_any_damage() {
    let mut r = vec![None; 27];
    r[13] = Some((IRON_PICK, 0));
    let mut worn = stack(IRON_PICK, 100, 1);
    worn.size = 1;
    let out = layout_remembered(&[Some(worn)], &Grid::chest(3), &r, Order::Groups);
    assert_eq!(out[13].as_ref().map(|s| (s.id, s.metadata)), Some((IRON_PICK, 100)));
}

#[test]
fn nothing_remembered_is_the_plain_layout() {
    let stacks: Vec<Option<ItemStack>> = vec![Some(stack(DIRT, 0, 5)), Some(stack(COAL, 0, 5)), Some(stack(WOOL, 3, 2))];
    for order in [Order::Rows, Order::Columns, Order::Groups, Order::GroupColumns] {
        let a = layout_remembered(&stacks, &Grid::chest(3), &vec![None; 27], order);
        let b = layout(&stacks, &Grid::chest(3), order);
        assert_eq!(names(&a), names(&b), "{order:?}");
    }
}

#[test]
fn the_remembered_layout_is_reached_by_the_planner_in_random_chests() {
    let mut rnd = JavaRandom::new(77);
    let ids = [STONE, DIRT, COBBLE, PLANKS, COAL, DIAMOND, APPLE, BREAD, TORCH, IRON_PICK, DIAMOND_PICK];
    for case in 0..400 {
        let rows = if case % 2 == 0 { 3 } else { 6 };
        let mut rig = Rig::new(rows);
        let n = rig.n();
        for slot in 0..n {
            if rnd.next_int_bounded(3) == 0 {
                let id = ids[rnd.next_int_bounded(ids.len() as i32) as usize];
                let max = if id >= 256 && !matches!(id, APPLE | COAL | DIAMOND | BREAD) { 1 } else { 64 };
                rig = rig.chest(slot, stack(id, 0, 1 + rnd.next_int_bounded(max)));
            }
        }
        // a remembered layout learnt from an earlier, differently arranged chest
        let earlier: Vec<Option<ItemStack>> = (0..n).map(|_| (rnd.next_int_bounded(3) == 0).then(|| stack(ids[rnd.next_int_bounded(ids.len() as i32) as usize], 0, 1))).collect();
        let r = learn(&earlier);
        let merged = mc_core::inv_sort::merged_multiset(&rig.chest_stacks().into_iter().flatten().collect::<Vec<_>>());
        let stacks: Vec<Option<ItemStack>> = merged.into_iter().map(Some).collect();
        let order = [Order::Rows, Order::Columns, Order::Groups, Order::GroupColumns][case % 4];
        let target = layout_remembered(&stacks, &rig.grid(), &r, order);
        let section: Vec<usize> = (0..n).collect();
        let (done, _) = replay(&rig, &section, &target);
        // a stack of every remembered kind in the chest went to a remembered slot of it (the first ones, the largest first)
        let have: Vec<i32> = done.chest_stacks().iter().flatten().map(|s| s.id).collect();
        for want in r.iter().flatten() {
            if have.contains(&want.0) {
                assert!(
                    r.iter().enumerate().any(|(i, w)| *w == Some(*want) && done.chest_stacks()[i].as_ref().is_some_and(|s| s.id == want.0)),
                    "case {case}: kind {} is in the chest but not in a remembered slot of it",
                    want.0
                );
            }
        }
    }
}

#[test]
fn chest_lines_round_trip_through_the_file() {
    let mut file = SortingFile::default();
    let entry = file.player_mut("Steve");
    let k1 = key("world-New_World", 120);
    let mut r = vec![None; 27];
    r[0] = Some((STONE, 0));
    r[26] = Some((WOOL, 14));
    assert!(entry.remember_chest(&k1, &r));
    let ender = ChestKey { scope: "world-New_World".into(), at: ChestAt::Ender };
    let mut e = vec![None; 27];
    e[4] = Some((DIAMOND, 0));
    assert!(entry.remember_chest(&ender, &e));
    let big = ChestKey { scope: "server-play.example.net_25565".into(), at: ChestAt::Block { dim: -1, x: -5, y: 10, z: 7, slots: 54 } };
    let mut b = vec![None; 54];
    b[53] = Some((COAL, 1));
    assert!(entry.remember_chest(&big, &b));
    entry.set_layout("Miner", preset("Miner").unwrap());
    let text = file.to_text();
    assert!(text.contains("chest world-New_World 0 120 64 -30 27 = 0:1:0 26:35:14"), "{text}");
    assert!(text.contains("chest world-New_World ender = 4:264:0"), "{text}");
    let parsed = SortingFile::parse(&text);
    assert!(parsed.problems.is_empty(), "{:?}", parsed.problems);
    let back = parsed.file.player("Steve").unwrap();
    assert_eq!(back.chest(&k1), Some(r.clone()));
    assert_eq!(back.chest(&ender), Some(e));
    assert_eq!(back.chest(&big), Some(b));
    assert_eq!(back.chest(&key("world-New_World", 121)), None, "another block");
    assert_eq!(back.chest(&key("world-Other", 120)), None, "another world");
    assert!(back.layout("Miner").is_some(), "the layouts stay");
    assert_eq!(parsed.file.to_text(), text, "the text is stable");
}

#[test]
fn remembering_again_replaces_forgetting_removes_and_an_empty_chest_remembers_nothing() {
    let mut file = SortingFile::default();
    let entry = file.player_mut("Alex");
    let k = key("world-a", 1);
    let mut r = vec![None; 27];
    r[1] = Some((APPLE, 0));
    assert!(entry.remember_chest(&k, &r));
    r[1] = Some((BREAD, 0));
    assert!(entry.remember_chest(&k, &r));
    assert_eq!(entry.extra.len(), 1, "one line per chest");
    assert_eq!(entry.chest(&k), Some(r));
    assert!(!entry.remember_chest(&key("world-a", 2), &vec![None; 27]), "an empty chest learns nothing");
    assert_eq!(entry.extra.len(), 1);
    assert!(entry.forget_chest(&k));
    assert!(!entry.forget_chest(&k));
    assert!(entry.extra.is_empty());
}

#[test]
fn unknown_lines_and_a_bad_chest_line_are_kept_and_never_misread() {
    let text = "# Rust inventory sorting (format 1). x\nplayer Steve\n  chest world-a 0 1 2 3 27 = 0:1:0 99:1:0\n  future thing 1 2\n  chest world-a 0 1 2 4 27 = 0:1:0\n";
    let parsed = SortingFile::parse(text);
    let p = parsed.file.player("Steve").unwrap();
    assert_eq!(p.chest(&ChestKey { scope: "world-a".into(), at: ChestAt::Block { dim: 0, x: 1, y: 2, z: 3, slots: 27 } }), None, "slot 99 is outside a chest");
    assert!(p.chest(&ChestKey { scope: "world-a".into(), at: ChestAt::Block { dim: 0, x: 1, y: 2, z: 4, slots: 27 } }).is_some());
    let out = parsed.file.to_text();
    assert!(out.contains("future thing 1 2") && out.contains("99:1:0"), "unknown and unreadable lines are written back as they were: {out}");
}

// ---- Quick Stack ----

fn kept_none() -> Vec<bool> {
    vec![false; 36]
}

#[test]
fn quick_stack_moves_the_stacks_the_chest_has_an_item_of_and_sorts_the_chest() {
    let rig = Rig::new(3)
        .chest(5, stack(COBBLE, 0, 30))
        .chest(9, stack(COAL, 0, 60))
        .chest(20, stack(DIAMOND, 0, 2))
        .player(9, stack(COBBLE, 0, 50)) // tops up 30 -> 64 and 16 over
        .player(10, stack(DIRT, 0, 64)) // not in the chest: stays
        .player(11, stack(COAL, 0, 10)) // 60 + 10 = 70: a new stack of 6
        .player(3, stack(DIAMOND, 0, 5)); // the hotbar never moves
    let d = quick_stack(&rig.chest_stacks(), &rig.grid(), &rig.player_stacks(), &kept_none(), Order::Rows, None).expect("a quick stack");
    // the chest is laid out afresh (Rows): sorted, no gaps
    let target_chest = names(&d.chest);
    let filled = target_chest.iter().take_while(|s| s.is_some()).count();
    assert!(target_chest[filled..].iter().all(Option::is_none), "the chest is packed: {target_chest:?}");
    let section: Vec<usize> = (0..27).chain(d.player_idx.iter().map(|&i| rig.window_slot(i))).collect();
    let mut target = d.chest.clone();
    target.extend(d.player.iter().cloned());
    let (done, clicks) = replay(&rig, &section, &target);
    assert!(clicks > 0);
    let player = done.player_stacks();
    assert_eq!(names(&player)[10], Some((DIRT, 0, 64)), "dirt stays");
    assert_eq!(names(&player)[3], Some((DIAMOND, 0, 5)), "the hotbar stays");
    assert!(player[9].is_none() && player[11].is_none(), "the matching stacks left the inventory: {:?}", names(&player));
    let chest = done.chest_stacks();
    let sum = |id: i32| chest.iter().flatten().filter(|s| s.id == id).map(|s| s.size).sum::<i32>();
    assert_eq!((sum(COBBLE), sum(COAL), sum(DIAMOND)), (80, 70, 2));
}

#[test]
fn quick_stack_honours_kept_slots_and_does_nothing_without_a_match() {
    let rig = Rig::new(3).chest(0, stack(COBBLE, 0, 10)).player(9, stack(COBBLE, 0, 20)).player(12, stack(DIRT, 0, 1));
    let mut kept = kept_none();
    kept[9] = true;
    assert!(quick_stack(&rig.chest_stacks(), &rig.grid(), &rig.player_stacks(), &kept, Order::Rows, None).is_none(), "the only match is kept");
    let rig = Rig::new(3).chest(0, stack(COBBLE, 0, 10)).player(12, stack(DIRT, 0, 1));
    assert!(quick_stack(&rig.chest_stacks(), &rig.grid(), &rig.player_stacks(), &kept_none(), Order::Rows, None).is_none());
}

#[test]
fn quick_stack_lays_a_remembered_chest_out_as_remembered() {
    let mut r = vec![None; 27];
    r[26] = Some((COBBLE, 0));
    let rig = Rig::new(3).chest(0, stack(COBBLE, 0, 10)).chest(1, stack(DIRT, 0, 10)).player(9, stack(COBBLE, 0, 20));
    let d = quick_stack(&rig.chest_stacks(), &rig.grid(), &rig.player_stacks(), &kept_none(), Order::Rows, Some(&r)).unwrap();
    assert_eq!(d.chest[26].as_ref().map(|s| (s.id, s.size)), Some((COBBLE, 30)));
    assert_eq!(d.chest[0].as_ref().map(|s| s.id), Some(DIRT));
}

// ---- Restock ----

fn hotbar_layout(rules: &[(usize, Vec<Rule>)]) -> Layout {
    let mut l = Layout::empty();
    for (slot, r) in rules {
        l.set_rules(*slot, r.clone()).unwrap();
    }
    l
}

fn restock_run(rig: &Rig, lay: &Layout) -> Option<(Rig, usize, mc_core::inv_sort::Restock)> {
    let rs = restock(&rig.chest_stacks(), &rig.player_stacks(), lay, &RankOptions::default())?;
    let section: Vec<usize> = rs.chest_idx.iter().copied().chain(rs.player_idx.iter().map(|&i| rig.window_slot(i))).collect();
    let mut target = rs.chest.clone();
    target.extend(rs.player.iter().cloned());
    let (done, clicks) = replay(rig, &section, &target);
    Some((done, clicks, rs))
}

#[test]
fn restock_tops_up_an_occupied_hotbar_slot_and_leaves_the_chest_cells_alone() {
    let lay = hotbar_layout(&[(0, vec![Rule::Item { id: TORCH, meta: 0 }])]);
    let rig = Rig::new(3).chest(2, stack(TORCH, 0, 20)).chest(7, stack(TORCH, 0, 50)).chest(8, stack(DIRT, 0, 9)).player(0, stack(TORCH, 0, 40));
    let (done, clicks, rs) = restock_run(&rig, &lay).expect("a restock");
    assert_eq!(rs.moved, 24);
    assert_eq!(done.player_stacks()[0].as_ref().map(|s| s.size), Some(64));
    let chest = done.chest_stacks();
    // 70 torches in the chest minus 24 = 46, in the cell that held the most (7); the other torch cell is empty; dirt untouched
    assert_eq!(names(&chest)[7], Some((TORCH, 0, 46)));
    assert!(chest[2].is_none());
    assert_eq!(names(&chest)[8], Some((DIRT, 0, 9)));
    assert!(clicks > 0);
}

#[test]
fn restock_fills_an_empty_ruled_slot_with_the_best_match_and_tops_it_up() {
    // h2: best pickaxe; h3: wool of any colour; h9: food
    let lay = hotbar_layout(&[
        (1, vec![Rule::tool(mc_core::inv_sort::ToolType::Pickaxe)]),
        (2, vec![Rule::ItemType { id: WOOL }]),
        (8, vec![Rule::Food]),
    ]);
    let rig = Rig::new(3)
        .chest(0, stack(IRON_PICK, 0, 1))
        .chest(1, stack(DIAMOND_PICK, 0, 1))
        .chest(2, stack(WOOL, 5, 30))
        .chest(3, stack(WOOL, 5, 50))
        .chest(4, stack(WOOL, 1, 64))
        .chest(5, stack(DIRT, 0, 64))
        .player(8, stack(BREAD, 0, 4));
    let (done, _, rs) = restock_run(&rig, &lay).expect("a restock");
    let p = names(&done.player_stacks());
    assert_eq!(p[1], Some((DIAMOND_PICK, 0, 1)), "the best pickaxe");
    assert_eq!(p[2], Some((WOOL, 1, 64)), "the largest wool stack is taken whole");
    assert_eq!(p[8], Some((BREAD, 0, 4)), "no bread in the chest: nothing happens");
    assert_eq!(rs.player_idx, vec![1, 2]);
    let chest = names(&done.chest_stacks());
    assert_eq!(chest[0], Some((IRON_PICK, 0, 1)));
    assert_eq!(chest[5], Some((DIRT, 0, 64)));
    assert!(chest[4].is_none());
    assert_eq!(chest[2], Some((WOOL, 5, 30)));
}

#[test]
fn restock_two_slots_of_one_kind_are_filled_in_order_and_only_the_last_is_partial() {
    let lay = hotbar_layout(&[(0, vec![Rule::Item { id: COBBLE, meta: 0 }]), (1, vec![Rule::Item { id: COBBLE, meta: 0 }])]);
    let rig = Rig::new(3).chest(0, stack(COBBLE, 0, 64)).chest(1, stack(COBBLE, 0, 40)).player(0, stack(COBBLE, 0, 30)).player(1, stack(COBBLE, 0, 40));
    let (done, _, _) = restock_run(&rig, &lay).expect("a restock");
    let p = names(&done.player_stacks());
    assert_eq!((p[0], p[1]), (Some((COBBLE, 0, 64)), Some((COBBLE, 0, 64))));
    let chest = names(&done.chest_stacks());
    assert_eq!(chest.iter().flatten().map(|s| s.2).sum::<i32>(), 104 + 70 - 128);
}

#[test]
fn restock_does_nothing_without_rules_a_match_or_a_gap() {
    let none = Layout::empty();
    let rig = Rig::new(3).chest(0, stack(TORCH, 0, 20)).player(0, stack(TORCH, 0, 4));
    assert!(restock(&rig.chest_stacks(), &rig.player_stacks(), &none, &RankOptions::default()).is_none(), "no rules");
    let lay = hotbar_layout(&[(0, vec![Rule::Item { id: TORCH, meta: 0 }])]);
    let full = Rig::new(3).chest(0, stack(TORCH, 0, 20)).player(0, stack(TORCH, 0, 64));
    assert!(restock(&full.chest_stacks(), &full.player_stacks(), &lay, &RankOptions::default()).is_none(), "the slot is full");
    let nothing = Rig::new(3).chest(0, stack(DIRT, 0, 20)).player(0, stack(TORCH, 0, 4));
    assert!(restock(&nothing.chest_stacks(), &nothing.player_stacks(), &lay, &RankOptions::default()).is_none(), "the chest has no torch");
    let mut keep = Layout::empty();
    keep.set_state(0, SlotState::KeepEmpty).unwrap();
    assert!(restock(&rig.chest_stacks(), &rig.player_stacks(), &keep, &RankOptions::default()).is_none(), "Keep Empty takes nothing");
    let mut locked = Layout::empty();
    locked.set_state(0, SlotState::Locked).unwrap();
    assert!(restock(&rig.chest_stacks(), &rig.player_stacks(), &locked, &RankOptions::default()).is_none(), "Locked takes nothing");
}

#[test]
fn restock_and_quick_stack_reach_their_targets_in_random_windows() {
    let mut rnd = JavaRandom::new(4321);
    let ids = [STONE, DIRT, COBBLE, PLANKS, COAL, DIAMOND, APPLE, BREAD, TORCH, IRON_PICK, DIAMOND_PICK, WOOL];
    let mut restocks = 0;
    let mut quick = 0;
    for case in 0..1500 {
        let rows = if case % 3 == 0 { 6 } else { 3 };
        let mut rig = Rig::new(rows);
        let pick = |rnd: &mut JavaRandom| {
            let id = ids[rnd.next_int_bounded(ids.len() as i32) as usize];
            let max = if matches!(id, IRON_PICK | DIAMOND_PICK) { 1 } else { 64 };
            let meta = if id == WOOL { rnd.next_int_bounded(3) } else { 0 };
            stack(id, meta, 1 + rnd.next_int_bounded(max))
        };
        for slot in 0..rig.n() {
            if rnd.next_int_bounded(2) == 0 {
                rig = rig.chest(slot, pick(&mut rnd));
            }
        }
        for idx in 0..36 {
            if rnd.next_int_bounded(3) == 0 {
                rig = rig.player(idx, pick(&mut rnd));
            }
        }
        // a random hotbar of rules
        let mut lay = Layout::empty();
        for h in 0..9 {
            match rnd.next_int_bounded(5) {
                0 => lay.set_rules(h, vec![Rule::Item { id: ids[rnd.next_int_bounded(ids.len() as i32) as usize], meta: 0 }]).unwrap(),
                1 => lay.set_rules(h, vec![Rule::ItemType { id: WOOL }]).unwrap(),
                2 => lay.set_rules(h, vec![Rule::Food, Rule::tool(mc_core::inv_sort::ToolType::Pickaxe)]).unwrap(),
                3 => lay.set_rules(h, vec![Rule::BuildingBlock]).unwrap(),
                _ => {}
            }
        }
        if restock_run(&rig, &lay).is_some() {
            restocks += 1;
        }
        let kept: Vec<bool> = (0..36).map(|_| rnd.next_int_bounded(6) == 0).collect();
        if let Some(d) = quick_stack(&rig.chest_stacks(), &rig.grid(), &rig.player_stacks(), &kept, [Order::Rows, Order::Groups][case % 2], None) {
            let section: Vec<usize> = (0..rig.n()).chain(d.player_idx.iter().map(|&i| rig.window_slot(i))).collect();
            let mut target = d.chest.clone();
            target.extend(d.player.iter().cloned());
            let (done, _) = replay(&rig, &section, &target);
            for (i, k) in kept.iter().enumerate() {
                if *k || i < 9 {
                    assert!(same(done.player_stacks()[i].as_ref(), rig.player_stacks()[i].as_ref()), "case {case}: slot {i} is kept or in the hotbar and changed");
                }
            }
            quick += 1;
        }
    }
    assert!(restocks > 100 && quick > 100, "the random windows must exercise both: {restocks} restocks, {quick} quick stacks");
}
