//! BP-14: the stonecutter menu (`MenuKind::Stonecutter`, `bp_stonecutter`): the input and the result slot, choosing a cut (the button click), the take
//! (one input per cut, the cut stays chosen while the input lasts), the shift-click in all its directions (bulk take, whole-or-nothing), the choice
//! resetting when the kind of input changes, and the close giving the input back.

use mc_core::inventory::PlayerInventory;
use mc_core::item::ItemStack;
use mc_core::menu::{Menu, MenuEvent, MenuKind, PlayerMenu};

const STONE: i32 = 1;
const COBBLE: i32 = 4;
const PLANKS: i32 = 5;
const STONE_SLAB: i32 = 44;
const STONE_BRICKS: i32 = 98;

struct Rig {
    inv: PlayerInventory,
    menu: PlayerMenu,
}

fn rig() -> Rig {
    Rig { inv: PlayerInventory::default(), menu: PlayerMenu::new(MenuKind::Stonecutter(1, 2, 3)) }
}

impl Rig {
    fn run<R>(&mut self, f: impl FnOnce(&mut Menu) -> R) -> (R, Vec<MenuEvent>) {
        let mut m = Menu { inv: &mut self.inv, menu: &mut self.menu, creative: false, events: Vec::new(), world: None };
        let r = f(&mut m);
        (r, m.events)
    }

    fn put_input(&mut self, id: i32, n: i32, meta: i32) {
        self.run(|m| m.set_item(0, Some(ItemStack::new(id, n, meta))));
    }

    fn choose(&mut self, i: i32) -> bool {
        self.run(|m| m.button_click(i, 0)).0
    }

    fn input(&self) -> Option<(i32, i32)> {
        self.menu.grid[0].as_ref().map(|s| (s.id, s.size))
    }

    fn result(&self) -> Option<(i32, i32, i32)> {
        self.menu.grid[1].as_ref().map(|s| (s.id, s.size, s.metadata))
    }

    /// The player's 36 slots as `(id, size, damage)`, hotbar slot 0 first (menu slots 29..38, then 2..29).
    fn count_of(&self, id: i32) -> i32 {
        self.inv.items.iter().flatten().filter(|s| s.id == id).map(|s| s.size).sum()
    }
}

#[test]
fn the_menu_has_two_slots_and_the_players_36() {
    let r = rig();
    assert_eq!((r.menu.grid.len(), r.menu.slots(), r.menu.main_start()), (2, 38, 2));
    assert!(!r.menu.has_result(), "slot 0 is the input, not a crafting result");
    assert_eq!(r.menu.slot_of_inventory(0), 29, "the hotbar");
    assert_eq!(r.menu.slot_of_inventory(9), 2, "the main inventory");
}

#[test]
fn an_input_offers_its_cuts_and_choosing_one_shows_the_result() {
    let mut r = rig();
    assert!(!r.choose(0), "nothing to cut");
    r.put_input(STONE, 3, 0);
    assert_eq!(r.result(), None, "no cut is chosen yet (modern: the list is shown, the result slot stays empty)");
    assert!(r.choose(0));
    assert_eq!(r.result(), Some((STONE_SLAB, 2, 0)), "stone -> 2 stone slabs");
    assert!(r.choose(4));
    assert_eq!(r.result(), Some((STONE_BRICKS, 1, 3)), "stone -> chiseled stone bricks");
    assert!(r.choose(1));
    assert_eq!(r.result(), Some((STONE_BRICKS, 1, 0)));
    assert!(!r.choose(5) && !r.choose(-1) && !r.choose(1000), "a cut past the list is refused");
    assert_eq!(r.result(), Some((STONE_BRICKS, 1, 0)), "...and changes nothing");
    assert_eq!(r.input(), Some((STONE, 3)), "choosing costs nothing");
}

#[test]
fn an_item_without_cuts_has_no_choice() {
    let mut r = rig();
    r.put_input(PLANKS, 4, 0);
    assert!(!r.choose(0));
    assert_eq!(r.result(), None);
}

#[test]
fn taking_the_result_costs_one_input_and_keeps_the_cut_while_the_input_lasts() {
    let mut r = rig();
    r.put_input(STONE, 2, 0);
    r.choose(0);
    let (_, ev) = r.run(|m| {
        m.click(1, 0, 0);
    });
    let c = r.inv.cursor.clone().expect("the result is on the cursor");
    assert_eq!((c.id, c.size, c.metadata), (STONE_SLAB, 2, 0));
    assert_eq!(r.input(), Some((STONE, 1)));
    assert_eq!(r.result(), Some((STONE_SLAB, 2, 0)), "the same cut is offered again");
    assert!(ev.iter().any(|e| matches!(e, MenuEvent::CutterTake { x: 1, y: 2, z: 3 })), "the server plays the cut sound at the block");
    assert!(ev.iter().any(|e| matches!(e, MenuEvent::Crafted { item: STONE_SLAB, amount: 2 })));
    // the cursor now holds slabs: a second take merges into it
    r.run(|m| {
        m.click(1, 0, 0);
    });
    let c = r.inv.cursor.clone().unwrap();
    assert_eq!((c.id, c.size), (STONE_SLAB, 4));
    assert_eq!(r.input(), None, "the last input is used up");
    assert_eq!(r.result(), None, "...and with it the result");
    assert_eq!(r.menu.cutter.selected, -1, "...and the choice");
}

#[test]
fn a_take_onto_a_different_cursor_item_does_nothing() {
    let mut r = rig();
    r.put_input(STONE, 2, 0);
    r.choose(0);
    r.inv.cursor = Some(ItemStack::new(PLANKS, 1, 0));
    r.run(|m| {
        m.click(1, 0, 0);
    });
    assert_eq!(r.input(), Some((STONE, 2)));
    assert_eq!(r.result(), Some((STONE_SLAB, 2, 0)));
    assert_eq!(r.inv.cursor.as_ref().map(|c| c.id), Some(PLANKS));
}

#[test]
fn the_result_slot_takes_nothing_in() {
    let mut r = rig();
    r.put_input(STONE, 2, 0);
    r.choose(0);
    r.inv.cursor = Some(ItemStack::new(STONE, 5, 0));
    r.run(|m| {
        m.click(1, 0, 0);
    });
    assert_eq!(r.result(), Some((STONE_SLAB, 2, 0)));
    assert_eq!(r.inv.cursor.as_ref().map(|c| (c.id, c.size)), Some((STONE, 5)));
    // an empty result slot refuses a placement too
    let mut r = rig();
    r.inv.cursor = Some(ItemStack::new(PLANKS, 1, 0));
    r.run(|m| {
        m.click(1, 0, 0);
    });
    assert_eq!(r.result(), None);
    assert_eq!(r.inv.cursor.as_ref().map(|c| c.size), Some(1));
}

#[test]
fn shift_clicking_the_result_takes_as_many_as_the_input_and_the_room_allow() {
    let mut r = rig();
    r.put_input(STONE, 5, 0);
    r.choose(0);
    r.run(|m| {
        m.click(1, 0, 1);
    });
    assert_eq!(r.count_of(STONE_SLAB), 10, "5 stone -> 10 slabs");
    assert_eq!(r.input(), None);
    assert_eq!(r.result(), None);
    // 2 input and the room for 2 more result stacks of slabs only: a full inventory takes none
    let mut r = rig();
    for i in 0..36 {
        r.inv.items[i] = Some(ItemStack::new(PLANKS, 64, 0));
    }
    r.put_input(STONE, 4, 0);
    r.choose(0);
    r.run(|m| {
        m.click(1, 0, 1);
    });
    assert_eq!(r.input(), Some((STONE, 4)), "no room: nothing is cut");
    assert_eq!(r.count_of(STONE_SLAB), 0);
}

#[test]
fn shift_clicking_a_result_that_fits_only_in_part_cuts_nothing() {
    let mut r = rig();
    // 35 slots full, the last one holds 63 slabs: room for exactly 1 of the 2 slabs of a cut
    for i in 0..35 {
        r.inv.items[i] = Some(ItemStack::new(PLANKS, 64, 0));
    }
    r.inv.items[35] = Some(ItemStack::new(STONE_SLAB, 63, 0));
    r.put_input(STONE, 3, 0);
    r.choose(0);
    r.run(|m| {
        m.click(1, 0, 1);
    });
    assert_eq!(r.input(), Some((STONE, 3)));
    assert_eq!(r.inv.items[35].as_ref().map(|s| s.size), Some(63));
    // a single-item cut (stairs) fits there
    let mut r = rig();
    for i in 0..35 {
        r.inv.items[i] = Some(ItemStack::new(PLANKS, 64, 0));
    }
    r.inv.items[35] = Some(ItemStack::new(67, 63, 0));
    r.put_input(COBBLE, 3, 0);
    r.choose(1);
    assert_eq!(r.result(), Some((67, 1, 0)), "cobblestone stairs");
    r.run(|m| {
        m.click(1, 0, 1);
    });
    assert_eq!(r.inv.items[35].as_ref().map(|s| s.size), Some(64));
    assert_eq!(r.input(), Some((COBBLE, 2)), "one cut, one stone; the stack is full so the shift-click stops");
}

#[test]
fn shift_clicking_from_the_inventory_fills_the_input_with_cuttable_items_only() {
    let mut r = rig();
    r.inv.items[0] = Some(ItemStack::new(STONE, 12, 0));
    r.inv.items[1] = Some(ItemStack::new(PLANKS, 12, 0));
    // the hotbar's first slot is menu slot 29
    r.run(|m| {
        m.click(29, 0, 1);
    });
    assert_eq!(r.input(), Some((STONE, 12)), "the whole stack goes to the input");
    assert!(r.inv.items[0].is_none());
    // a plank moves along the inventory (hotbar -> main), not into the input
    r.run(|m| {
        m.click(30, 0, 1);
    });
    assert_eq!(r.input(), Some((STONE, 12)));
    assert!(r.inv.items[1].is_none() && r.inv.items[9].as_ref().map(|s| s.id) == Some(PLANKS), "{:?}", r.inv.items[9]);
    // and back
    r.run(|m| {
        m.click(2, 0, 1);
    });
    assert!(r.inv.items[9].is_none() && r.inv.items[0].as_ref().map(|s| s.id) == Some(PLANKS) || r.inv.items[1].as_ref().map(|s| s.id) == Some(PLANKS));
    // the input comes back by a shift-click on it, and its list goes away
    r.choose(0);
    assert!(r.result().is_some());
    r.run(|m| {
        m.click(0, 0, 1);
    });
    assert_eq!(r.input(), None);
    assert_eq!(r.result(), None);
    assert_eq!(r.count_of(STONE), 12);
}

#[test]
fn another_kind_of_input_forgets_the_choice_and_the_same_kind_keeps_it() {
    let mut r = rig();
    r.put_input(STONE, 2, 0);
    r.choose(1);
    assert_eq!(r.result(), Some((STONE_BRICKS, 1, 0)));
    // a top-up of the same kind (the cursor drops 5 more stone on it): choice and result stay
    r.inv.cursor = Some(ItemStack::new(STONE, 5, 0));
    r.run(|m| {
        m.click(0, 0, 0);
    });
    assert_eq!(r.input(), Some((STONE, 7)));
    assert_eq!((r.menu.cutter.selected, r.result()), (1, Some((STONE_BRICKS, 1, 0))));
    // swapping the stack for cobblestone: the list is another one, nothing chosen
    r.inv.cursor = Some(ItemStack::new(COBBLE, 3, 0));
    r.run(|m| {
        m.click(0, 0, 0);
    });
    assert_eq!(r.input(), Some((COBBLE, 3)));
    assert_eq!((r.menu.cutter.selected, r.result()), (-1, None));
    assert_eq!(r.inv.cursor.as_ref().map(|c| (c.id, c.size)), Some((STONE, 7)));
    assert!(r.choose(2), "cobblestone has a wall");
    assert_eq!(r.result(), Some((139, 1, 0)));
}

#[test]
fn the_variants_of_a_family_have_their_own_lists() {
    let mut r = rig();
    r.put_input(24, 1, 0);
    assert!(r.choose(3));
    assert_eq!(r.result(), Some((24, 1, 2)), "sandstone -> smooth sandstone");
    r.put_input(24, 1, 1);
    assert!(!r.choose(0), "chiseled sandstone is an output only");
    r.put_input(48, 1, 0);
    assert!(r.choose(0) && !r.choose(1));
    assert_eq!(r.result(), Some((139, 1, 1)), "mossy cobblestone -> mossy wall");
}

#[test]
fn closing_gives_the_input_back_and_forgets_the_choice() {
    let mut r = rig();
    r.put_input(STONE, 9, 0);
    r.choose(2);
    r.inv.cursor = Some(ItemStack::new(PLANKS, 2, 0));
    let (_, ev) = r.run(|m| m.close());
    let dropped: Vec<(i32, i32)> = ev.iter().filter_map(|e| if let MenuEvent::Drop(s) = e { Some((s.id, s.size)) } else { None }).collect();
    assert_eq!(dropped, [(PLANKS, 2), (STONE, 9)], "the cursor first, then the input; the result is not an item");
    assert_eq!((r.input(), r.result(), r.menu.cutter.selected), (None, None, -1));
}

#[test]
fn a_double_click_does_not_gather_from_the_result_and_the_hotbar_swap_takes_it_like_a_click() {
    let mut r = rig();
    r.put_input(STONE, 4, 0);
    r.choose(0);
    r.inv.cursor = Some(ItemStack::new(STONE_SLAB, 3, 0));
    r.run(|m| {
        m.click(5, 0, 6);
    });
    assert_eq!(r.input(), Some((STONE, 4)), "the double-click gathering leaves the result alone");
    assert_eq!(r.inv.cursor.as_ref().map(|c| c.size), Some(3));
    // hotbar key 1 over the result: the slabs go to hotbar slot 0 and the cut is paid
    r.inv.cursor = None;
    r.run(|m| {
        m.click(1, 0, 2);
    });
    assert_eq!(r.inv.items[0].as_ref().map(|s| (s.id, s.size)), Some((STONE_SLAB, 2)));
    assert_eq!(r.input(), Some((STONE, 3)));
}
