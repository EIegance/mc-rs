//! EXT-SORT-9: the Deposit bind (design decision `ext-sort-9`). The target of `deposit` is turned into clicks by the planner and the clicks are
//! replayed with `Menu::click` on clones, so every case here is a real chest window with a real end state.

use std::collections::BTreeMap;

use mc_core::inv_sort::key::lookup;
use mc_core::inv_sort::{deposit, layout, max_stack, merged_multiset, plan, Deposit, DepositMode, Grid, Kind, Order, PlanOpts};
use mc_core::inventory::PlayerInventory;
use mc_core::item::ItemStack;
use mc_core::menu::{slot_of, slot_of_mut, Menu, MenuKind, PlayerMenu};
use mc_core::world::chests::ChestInventory;
use mc_jvm::JavaRandom;

const STONE: i32 = 1;
const DIRT: i32 = 3;
const COBBLE: i32 = 4;
const IRON_SWORD: i32 = 267;
const DIAMOND: i32 = 264;
const APPLE: i32 = 260;
const COAL: i32 = 263;
const IRON_PICK: i32 = 257;

fn stack(id: i32, meta: i32, n: i32) -> ItemStack {
    ItemStack::new(id, n, meta)
}

/// A chest window (27 or 54 slots) with the chest contents `chest` (`(slot, stack)`), the player's `inv` (`(index, stack)`; the index is the
/// layout's: 0..9 the hotbar, 9..36 the main inventory) and a cursor.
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

    fn cursor(mut self, s: ItemStack) -> Rig {
        self.inv.cursor = Some(s);
        self
    }

    fn n(&self) -> usize {
        self.rows * 9
    }

    /// The window slot of a layout index.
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

fn kept_of(slots: &[usize]) -> Vec<bool> {
    (0..36).map(|i| slots.contains(&i)).collect()
}

fn total_of(stacks: &[Option<ItemStack>], id: i32) -> i32 {
    stacks.iter().flatten().filter(|s| s.id == id).map(|s| s.size).sum()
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

/// What a deposit did: the window after the clicks and the number of clicks.
struct Done {
    rig: Rig,
    clicks: usize,
    moved: i32,
}

/// Runs a deposit: the target, the plan, the replay; asserts what must hold for every deposit.
fn run(rig: &Rig, kept: &[bool], mode: DepositMode, order: Order) -> Option<Done> {
    let chest = rig.chest_stacks();
    let player = rig.player_stacks();
    let d: Deposit = deposit(&chest, &rig.grid(), &player, kept, rig.inv.cursor.as_ref(), mode, order)?;
    let mut section: Vec<usize> = (0..rig.n()).collect();
    section.extend(d.player_idx.iter().map(|&i| rig.window_slot(i)));
    let mut target = d.chest.clone();
    target.extend(d.player.iter().cloned());
    // the target is a valid multiset: the planner accepts it, and the clicks reach it
    let p = plan(&rig.inv, &rig.menu, &section, &target, &PlanOpts::default()).unwrap_or_else(|e| panic!("{mode:?} {order:?}: {e}"));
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
    // nothing is lost, kept slots and everything else outside the section never changed
    assert_eq!(totals(&rig.inv, &rig.menu), totals(&inv, &menu), "the totals changed");
    for s in 0..menu.slots() {
        if !section.contains(&s) {
            assert!(same(slot_of(&inv, &menu, s), slot_of(&rig.inv, &rig.menu, s)), "slot {s} outside the section changed");
        }
    }
    for (i, &k) in kept.iter().enumerate() {
        if k {
            let w = rig.window_slot(i);
            assert!(!section.contains(&w), "kept slot {i} is in the section");
        }
    }
    // the chest only gains, by exactly `moved` items
    let after = Rig { inv, menu, rows: rig.rows };
    let gained: i32 = after.chest_stacks().iter().flatten().map(|s| s.size).sum::<i32>() - chest.iter().flatten().map(|s| s.size).sum::<i32>();
    assert_eq!(gained, d.moved, "the chest gained {gained}, the deposit says {}", d.moved);
    Some(Done { rig: after, clicks: p.steps.len(), moved: d.moved })
}

fn smart(rig: &Rig, kept: &[bool]) -> Option<Done> {
    run(rig, kept, DepositMode::Smart, Order::Groups)
}

#[test]
fn the_test_items_are_in_the_groups_the_cases_rely_on() {
    let g = |id| lookup(id, 0).unwrap().group;
    assert_ne!(g(STONE), g(DIRT), "dirt is a natural block, stone a stone block");
    assert_eq!(g(STONE), g(COBBLE));
    assert_ne!(g(STONE), g(DIAMOND));
    assert_ne!(g(STONE), g(APPLE));
    assert_ne!(g(IRON_SWORD), g(APPLE));
}

#[test]
fn smart_moves_what_the_chest_has_by_item_or_by_group() {
    // stone in the chest; the inventory has stone (exact), cobble (group), dirt, a diamond and coal (no match)
    let rig = Rig::new(3)
        .chest(0, stack(STONE, 0, 20))
        .chest(5, stack(APPLE, 0, 3))
        .player(9, stack(STONE, 0, 30))
        .player(10, stack(COBBLE, 0, 40))
        .player(11, stack(DIRT, 0, 5))
        .player(12, stack(DIAMOND, 0, 7))
        .player(0, stack(COAL, 0, 9));
    let d = smart(&rig, &kept_of(&[])).expect("a deposit");
    let chest = d.rig.chest_stacks();
    let inv = d.rig.player_stacks();
    assert_eq!(total_of(&chest, STONE), 50, "stone is topped up");
    assert_eq!(total_of(&chest, COBBLE), 40, "cobblestone has the group of stone");
    assert_eq!(total_of(&chest, DIRT), 0, "dirt is another group");
    assert_eq!(total_of(&inv, DIRT), 5);
    assert_eq!(total_of(&chest, APPLE), 3, "the chest's apples stay");
    assert_eq!(total_of(&chest, DIAMOND), 0, "no match: stays");
    assert_eq!(total_of(&chest, COAL), 0);
    assert_eq!(total_of(&inv, DIAMOND), 7);
    assert_eq!(total_of(&inv, COAL), 9);
    assert_eq!(total_of(&inv, STONE) + total_of(&inv, COBBLE), 0, "everything that matched went");
    assert_eq!(d.moved, 30 + 40);
    // the stack that was in the chest stays in its cell
    assert_eq!(chest[0].as_ref().map(|s| (s.id, s.size)), Some((STONE, 50)));
    assert_eq!(chest[5].as_ref().map(|s| (s.id, s.size)), Some((APPLE, 3)));
}

#[test]
fn merge_first_then_the_cells_of_the_group_then_the_first_free_ones() {
    // Rows order: the preset puts the sorted stacks in reading order. Stone 64 (kept in place) then stone 28 is the second stack: cell 1.
    let rig = Rig::new(3).chest(0, stack(STONE, 0, 40)).player(9, stack(STONE, 0, 52)).player(10, stack(COBBLE, 0, 3));
    let d = run(&rig, &kept_of(&[]), DepositMode::Smart, Order::Rows).expect("a deposit");
    let chest = d.rig.chest_stacks();
    assert_eq!(chest[0].as_ref().map(|s| (s.id, s.size)), Some((STONE, 64)), "topped up");
    assert_eq!(chest[1].as_ref().map(|s| (s.id, s.size)), Some((STONE, 28)), "the rest in the next cell of the preset");
    assert_eq!(chest[2].as_ref().map(|s| (s.id, s.size)), Some((COBBLE, 3)), "cobblestone follows stone in the order of the table");
    // a cell of the preset that is taken: the stack goes to the first free cell instead
    let rig = Rig::new(3).chest(0, stack(STONE, 0, 64)).chest(1, stack(APPLE, 0, 1)).player(9, stack(STONE, 0, 10));
    let d = run(&rig, &kept_of(&[]), DepositMode::Smart, Order::Rows).expect("a deposit");
    let chest = d.rig.chest_stacks();
    assert_eq!(chest[1].as_ref().map(|s| s.id), Some(APPLE), "what was in the chest stays");
    assert_eq!(chest[2].as_ref().map(|s| (s.id, s.size)), Some((STONE, 10)), "the first free cell");
}

#[test]
fn the_group_region_of_the_container_preset_is_used_when_free() {
    // Groups order: stone (building) in the first row, apples (food) in their own row. The new stone stack goes to the stone region
    // although the cell before it is free as well.
    let rig = Rig::new(3).chest(0, stack(STONE, 0, 64)).chest(9, stack(APPLE, 0, 3)).player(9, stack(STONE, 0, 10));
    let d = smart(&rig, &kept_of(&[])).expect("a deposit");
    let chest = d.rig.chest_stacks();
    let cell = chest.iter().position(|s| s.as_ref().is_some_and(|s| s.id == STONE && s.size == 10)).unwrap();
    assert!(cell < 9, "the new stone stack is in the first row, the stone region (cell {cell})");
    assert_eq!(chest[9].as_ref().map(|s| s.id), Some(APPLE));
}

#[test]
fn kept_slots_never_move_even_when_they_match() {
    let rig = Rig::new(3)
        .chest(0, stack(STONE, 0, 10))
        .player(0, stack(STONE, 0, 64))
        .player(1, stack(IRON_SWORD, 0, 1))
        .player(9, stack(STONE, 0, 20))
        .player(30, stack(COBBLE, 0, 8));
    let kept = kept_of(&[0, 30]);
    let d = smart(&rig, &kept).expect("a deposit");
    let inv = d.rig.player_stacks();
    assert_eq!(inv[0].as_ref().map(|s| (s.id, s.size)), Some((STONE, 64)), "the kept hotbar stone stays");
    assert_eq!(inv[30].as_ref().map(|s| (s.id, s.size)), Some((COBBLE, 8)), "the kept main slot stays");
    assert_eq!(inv[1].as_ref().map(|s| s.id), Some(IRON_SWORD), "no match: stays");
    assert_eq!(total_of(&d.rig.chest_stacks(), STONE), 30);
    // all mode: the sword goes, the kept ones stay
    let d = run(&rig, &kept, DepositMode::All, Order::Groups).expect("a deposit");
    let inv = d.rig.player_stacks();
    assert_eq!(inv[0].as_ref().map(|s| (s.id, s.size)), Some((STONE, 64)));
    assert_eq!(inv[30].as_ref().map(|s| (s.id, s.size)), Some((COBBLE, 8)));
    assert_eq!(total_of(&inv, IRON_SWORD), 0, "deposit all takes the sword");
    assert_eq!(total_of(&d.rig.chest_stacks(), IRON_SWORD), 1);
    assert_eq!(total_of(&d.rig.chest_stacks(), STONE), 30);
}

#[test]
fn everything_kept_or_nothing_matching_does_nothing() {
    let rig = Rig::new(3).chest(0, stack(STONE, 0, 10)).player(0, stack(STONE, 0, 64)).player(9, stack(DIAMOND, 0, 2));
    assert!(smart(&rig, &kept_of(&[0])).is_none(), "the only matching stack is kept, the diamond does not match");
    assert!(run(&rig, &kept_of(&[0, 9]), DepositMode::All, Order::Groups).is_none(), "all kept");
    let empty = Rig::new(3).chest(0, stack(STONE, 0, 10));
    assert!(smart(&empty, &kept_of(&[])).is_none() && run(&empty, &kept_of(&[]), DepositMode::All, Order::Groups).is_none(), "nothing to deposit");
}

#[test]
fn deposit_all_lays_the_chest_out_with_its_preset() {
    let mut rig = Rig::new(3).chest(7, stack(APPLE, 0, 4)).chest(20, stack(STONE, 0, 64)).chest(21, stack(DIAMOND, 0, 3));
    for (i, id) in [COAL, COBBLE, IRON_SWORD, DIRT, IRON_PICK].into_iter().enumerate() {
        rig = rig.player(9 + i, stack(id, 0, if max_stack(id) == 1 { 1 } else { 12 }));
    }
    rig = rig.player(2, stack(STONE, 0, 30)).player(3, stack(APPLE, 0, 60));
    for order in [Order::Rows, Order::Columns, Order::Groups, Order::GroupColumns] {
        let d = run(&rig, &kept_of(&[]), DepositMode::All, order).expect("a deposit");
        // every non-kept item is in the chest and the chest is the preset layout of its contents
        assert!(d.rig.player_stacks().iter().all(|s| s.is_none()), "{order:?}: the inventory is empty");
        let merged: Vec<Option<ItemStack>> = merged_multiset(&d.rig.chest_stacks().into_iter().flatten().collect::<Vec<_>>()).into_iter().map(Some).collect();
        let want = layout(&merged, &Grid::chest(3), order);
        for (i, w) in want.iter().enumerate() {
            assert!(same(d.rig.chest_stacks()[i].as_ref(), w.as_ref()), "{order:?}: cell {i}");
        }
        assert_eq!(total_of(&d.rig.chest_stacks(), APPLE), 64);
        assert_eq!(total_of(&d.rig.chest_stacks(), STONE), 94);
    }
}

#[test]
fn a_full_chest_takes_only_what_tops_up() {
    // 27 different kinds fill the chest; one of them is a partial stack of stone
    let mut rig = Rig::new(3);
    for i in 0..27 {
        rig = rig.chest(i, if i == 4 { stack(STONE, 0, 50) } else { stack(35, i as i32 % 16, 1 + (i as i32 % 7)) });
    }
    // (wool metadata 0..15 gives 16 kinds; the rest are single-item kinds that cannot be topped up: tools with different damage)
    for i in 16..27 {
        if i != 4 {
            rig = rig.chest(i, stack(IRON_PICK, i as i32, 1));
        }
    }
    let rig = rig.player(9, stack(STONE, 0, 30)).player(10, stack(DIAMOND, 0, 5)).player(11, stack(IRON_PICK, 100, 1));
    for mode in [DepositMode::Smart, DepositMode::All] {
        let d = run(&rig, &kept_of(&[]), mode, Order::Rows).expect("a deposit");
        let chest = d.rig.chest_stacks();
        let inv = d.rig.player_stacks();
        assert_eq!(total_of(&chest, STONE), 64, "{mode:?}: only the partial stack takes stone");
        assert_eq!(total_of(&inv, STONE), 16, "{mode:?}: the rest stays");
        assert_eq!(total_of(&inv, DIAMOND), 5, "{mode:?}: no free cell");
        assert_eq!(total_of(&inv, IRON_PICK), 1);
        assert_eq!(chest.iter().flatten().count(), 27, "{mode:?}: the chest stays full");
    }
    // a completely full chest with no partial stack: nothing moves
    let mut rig = Rig::new(3);
    for i in 0..27 {
        rig = rig.chest(i, stack(IRON_PICK, i as i32, 1));
    }
    let rig = rig.player(9, stack(IRON_PICK, 3, 1)).player(10, stack(STONE, 0, 1));
    assert!(smart(&rig, &kept_of(&[])).is_none());
    assert!(run(&rig, &kept_of(&[]), DepositMode::All, Order::Groups).is_none());
}

#[test]
fn when_cells_are_short_exact_items_come_before_group_matches() {
    // one free cell: the chest holds stone and a full stack of apples; the inventory has cobblestone (the group of stone, sorts first) and
    // a full stack of apples (the exact item, a new stack)
    let mut rig = Rig::new(3);
    for i in 0..26 {
        rig = rig.chest(i, if i == 0 { stack(STONE, 0, 64) } else if i == 1 { stack(APPLE, 0, 64) } else { stack(IRON_PICK, i as i32, 1) });
    }
    // free cell: 26. Inventory: cobblestone (group, sorts with stone), apples 64 (exact kind apple, a full new stack)
    let rig = rig.player(9, stack(COBBLE, 0, 5)).player(10, stack(APPLE, 0, 64));
    let d = smart(&rig, &kept_of(&[])).expect("a deposit");
    assert_eq!(total_of(&d.rig.chest_stacks(), APPLE), 128, "the exact item got the free cell");
    assert_eq!(total_of(&d.rig.player_stacks(), COBBLE), 5, "the group match did not fit");
    assert_eq!(d.moved, 64);
}

#[test]
fn damageable_items_match_whatever_their_damage() {
    let rig = Rig::new(3).chest(0, stack(IRON_PICK, 10, 1)).player(9, stack(IRON_PICK, 200, 1)).player(10, stack(IRON_SWORD, 0, 1));
    let d = smart(&rig, &kept_of(&[])).expect("a deposit");
    let chest = d.rig.chest_stacks();
    assert_eq!(chest.iter().flatten().filter(|s| s.id == IRON_PICK).count(), 2, "the pickaxe of other wear is the same item");
    // the iron sword does not share an id with the pickaxe: it goes only if both are in one group of the table
    let same_group = lookup(IRON_SWORD, 0).unwrap().group == lookup(IRON_PICK, 0).unwrap().group;
    assert_eq!(chest.iter().flatten().any(|s| s.id == IRON_SWORD), same_group);
}

#[test]
fn the_cursor_is_a_stack_of_the_inventory() {
    // the cursor holds stone: it is deposited like the stone in the inventory
    let rig = Rig::new(3).chest(0, stack(STONE, 0, 20)).player(9, stack(STONE, 0, 10)).cursor(stack(STONE, 0, 15));
    let d = smart(&rig, &kept_of(&[])).expect("a deposit");
    assert_eq!(total_of(&d.rig.chest_stacks(), STONE), 45);
    assert!(d.rig.inv.cursor.is_none());
    // a cursor stack that does not match is put down in the inventory (the slot of its kind, else an empty slot that is not kept)
    let rig = Rig::new(3).chest(0, stack(STONE, 0, 20)).player(9, stack(STONE, 0, 10)).player(0, stack(DIAMOND, 0, 1)).cursor(stack(DIAMOND, 0, 15));
    let d = smart(&rig, &kept_of(&[0])).expect("a deposit");
    assert_eq!(total_of(&d.rig.chest_stacks(), STONE), 30);
    assert_eq!(total_of(&d.rig.chest_stacks(), DIAMOND), 0);
    assert_eq!(total_of(&d.rig.player_stacks(), DIAMOND), 16);
    assert_eq!(d.rig.player_stacks()[0].as_ref().map(|s| s.size), Some(1), "the kept slot is not used");
    // no empty slot: the slot the deposit emptied takes the cursor stack
    let mut rig = Rig::new(3).chest(0, stack(STONE, 0, 20)).player(9, stack(STONE, 0, 10)).cursor(stack(DIAMOND, 0, 15));
    for i in (0..36).filter(|&i| i != 9) {
        rig = rig.player(i, stack(35, i as i32 % 16, 1));
    }
    let mut kept = vec![true; 36];
    kept[9] = false;
    let d = smart(&rig, &kept).expect("a deposit");
    assert_eq!(d.rig.player_stacks()[9].as_ref().map(|s| (s.id, s.size)), Some((DIAMOND, 15)));
    // no room anywhere for the cursor: nothing happens
    let mut rig = Rig::new(3).chest(0, stack(STONE, 0, 20)).player(9, stack(COAL, 0, 10)).cursor(stack(DIAMOND, 0, 15));
    for i in (0..36).filter(|&i| i != 9) {
        rig = rig.player(i, stack(35, i as i32 % 16, 1));
    }
    assert!(smart(&rig, &kept_of(&[])).is_none());
}

#[test]
fn a_double_chest_and_every_order() {
    let mut rig = Rig::new(6);
    for i in 0..30 {
        rig = rig.chest(i * 2, stack(IRON_PICK, i as i32, 1));
    }
    rig = rig.chest(1, stack(STONE, 0, 64)).chest(3, stack(STONE, 0, 12));
    for i in 0..20 {
        rig = rig.player(9 + i, if i % 2 == 0 { stack(STONE, 0, 33 + i as i32) } else { stack(IRON_PICK, 300 + i as i32, 1) });
    }
    for order in [Order::Rows, Order::Columns, Order::Groups, Order::GroupColumns] {
        for mode in [DepositMode::Smart, DepositMode::All] {
            let d = run(&rig, &kept_of(&[]), mode, order);
            let d = d.unwrap_or_else(|| panic!("{mode:?} {order:?}: a deposit"));
            assert!(d.moved > 0 && d.clicks > 0);
        }
    }
}

// ---- random cases ----

struct Gen {
    rnd: JavaRandom,
}

impl Gen {
    fn int(&self, n: i32) -> i32 {
        self.rnd.next_int_bounded(n)
    }

    fn item(&self) -> ItemStack {
        const IDS: [i32; 14] = [STONE, DIRT, COBBLE, DIAMOND, APPLE, COAL, IRON_PICK, IRON_SWORD, 35, 296, 297, 280, 346, 262];
        let id = IDS[self.int(IDS.len() as i32) as usize];
        let max = max_stack(id);
        let meta = if id == 35 { self.int(3) } else if max == 1 { self.int(40) } else { 0 };
        let n = if max == 1 { 1 } else { 1 + self.int(max) };
        stack(id, meta, n)
    }
}

#[test]
fn random_windows_reach_their_deposit_targets() {
    let g = Gen { rnd: JavaRandom::new(97) };
    let mut deposits = 0;
    for case in 0..1500 {
        let rows = if g.int(3) == 0 { 6 } else { 3 };
        let mut rig = Rig::new(rows);
        let fill = 1 + g.int(10);
        for s in 0..rows * 9 {
            if g.int(10) < fill {
                rig = rig.chest(s, g.item());
            }
        }
        for i in 0..36 {
            if g.int(2) == 0 {
                rig = rig.player(i, g.item());
            }
        }
        if g.int(8) == 0 {
            rig = rig.cursor(g.item());
        }
        let kept: Vec<bool> = (0..36).map(|_| g.int(5) == 0).collect();
        for mode in [DepositMode::Smart, DepositMode::All] {
            let order = [Order::Rows, Order::Columns, Order::Groups, Order::GroupColumns][g.int(4) as usize];
            let before = rig.player_stacks();
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&rig, &kept, mode, order)));
            let done = match outcome {
                Ok(d) => d,
                Err(_) => panic!("case {case} {mode:?} {order:?} failed"),
            };
            if let Some(d) = done {
                deposits += 1;
                let after = d.rig.player_stacks();
                for i in 0..36 {
                    if kept[i] {
                        assert!(same(before[i].as_ref(), after[i].as_ref()), "case {case}: kept slot {i}");
                    }
                }
                if mode == DepositMode::Smart {
                    // an item whose kind and group the chest did not hold before never goes in
                    let held: Vec<ItemStack> = rig.chest_stacks().into_iter().flatten().collect();
                    for s in d.rig.chest_stacks().into_iter().flatten() {
                        let was = held.iter().any(|h| h.id == s.id || lookup(h.id, h.metadata).map(|e| e.group) == lookup(s.id, s.metadata).map(|e| e.group));
                        assert!(was, "case {case}: {} was not matched", s.id);
                    }
                }
            }
        }
    }
    assert!(deposits > 1000, "{deposits} deposits ran");
}
