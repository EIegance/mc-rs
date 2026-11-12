//! `craft_shift_into_grid`: a shift-click (window click mode 1, button 2) of an inventory stack at a crafting table puts it into the
//! 3x3 grid first (the matching stacks, then the first empty slot), and only what does not fit goes the vanilla way (inventory <->
//! hotbar). Button 0 (the vanilla shift-click) never touches the grid; the grid's and the result's shift-clicks stay vanilla.

use mc_core::inventory::PlayerInventory;
use mc_core::item::ItemStack;
use mc_core::menu::{Menu, MenuKind, PlayerMenu, CRAFT_SHIFT_BUTTON};

const STONE: i32 = 1;
const GRASS: i32 = 2;

fn stack(id: i32, size: i32) -> Option<ItemStack> {
    Some(ItemStack::new(id, size, 0))
}

/// A crafting table's menu with an empty inventory.
fn table() -> (PlayerInventory, PlayerMenu) {
    (PlayerInventory::default(), PlayerMenu::new(MenuKind::CraftingTable(0, 0, 0)))
}

/// A shift-click of menu slot `id` with `button` (mode 1).
fn shift(inv: &mut PlayerInventory, menu: &mut PlayerMenu, id: i32, button: i32) {
    let mut m = Menu { inv, menu, creative: false, events: Vec::new(), world: None };
    m.click(id, button, 1);
}

fn size_of(s: &Option<ItemStack>) -> i32 {
    s.as_ref().map_or(0, |s| s.size)
}

#[test]
fn a_shift_click_merges_into_the_matching_grid_stack() {
    let (mut inv, mut menu) = table();
    menu.grid[0] = stack(STONE, 5);
    inv.items[9] = stack(STONE, 3); // menu slot 10: the first main slot
    shift(&mut inv, &mut menu, 10, CRAFT_SHIFT_BUTTON);
    assert_eq!(size_of(&menu.grid[0]), 8, "the stack joins the grid's stone");
    assert!(inv.items[9].is_none(), "the inventory slot is empty");
    assert!(inv.items[0].is_none(), "nothing went to the hotbar");
}

#[test]
fn an_empty_grid_takes_the_whole_stack_in_its_first_empty_slot() {
    let (mut inv, mut menu) = table();
    inv.items[9] = stack(STONE, 16);
    shift(&mut inv, &mut menu, 10, CRAFT_SHIFT_BUTTON);
    assert_eq!(size_of(&menu.grid[0]), 16);
    assert!(inv.items[9].is_none());

    // a grid with another item in slot 1: the stone goes to the first empty slot (2), not onto the grass
    let (mut inv, mut menu) = table();
    menu.grid[0] = stack(GRASS, 1);
    inv.items[9] = stack(STONE, 16);
    shift(&mut inv, &mut menu, 10, CRAFT_SHIFT_BUTTON);
    assert_eq!(size_of(&menu.grid[0]), 1);
    assert_eq!(menu.grid[1].as_ref().map(|s| (s.id, s.size)), Some((STONE, 16)));
    assert!(inv.items[9].is_none());
}

#[test]
fn a_full_grid_falls_back_to_the_hotbar() {
    // every grid slot full of grass: nothing fits, the vanilla move takes the stone to the first empty hotbar slot
    let (mut inv, mut menu) = table();
    for g in menu.grid.iter_mut().take(9) {
        *g = stack(GRASS, 64);
    }
    inv.items[9] = stack(STONE, 3);
    shift(&mut inv, &mut menu, 10, CRAFT_SHIFT_BUTTON);
    assert_eq!(inv.items[0].as_ref().map(|s| (s.id, s.size)), Some((STONE, 3)), "menu slot 37 is the first hotbar slot");
    assert!(inv.items[9].is_none());
    assert!(menu.grid.iter().take(9).all(|g| size_of(g) == 64), "the grid is untouched");

    // a matching stone stack that is already full is no room either (the other grid slots are full too)
    let (mut inv, mut menu) = table();
    menu.grid[0] = stack(STONE, 64);
    for g in menu.grid.iter_mut().skip(1) {
        *g = stack(GRASS, 64);
    }
    inv.items[9] = stack(STONE, 3);
    shift(&mut inv, &mut menu, 10, CRAFT_SHIFT_BUTTON);
    assert_eq!(size_of(&menu.grid[0]), 64);
    assert_eq!(inv.items[0].as_ref().map(|s| s.size), Some(3));
}

#[test]
fn a_part_that_fits_the_grid_goes_there_and_the_rest_to_the_hotbar() {
    // the grid has room for two in its stone stack and nowhere else: the other slots are full of grass
    let (mut inv, mut menu) = table();
    menu.grid[0] = stack(STONE, 62);
    for g in menu.grid.iter_mut().skip(1) {
        *g = stack(GRASS, 64);
    }
    inv.items[9] = stack(STONE, 5);
    shift(&mut inv, &mut menu, 10, CRAFT_SHIFT_BUTTON);
    assert_eq!(size_of(&menu.grid[0]), 64, "two fill the grid's stack");
    assert_eq!(inv.items[0].as_ref().map(|s| s.size), Some(3), "three go to the hotbar");
    assert!(inv.items[9].is_none());
}

#[test]
fn the_hotbar_is_grid_first_too_and_the_vanilla_button_is_not() {
    // a hotbar stack (menu slot 37) asks the same way
    let (mut inv, mut menu) = table();
    menu.grid[0] = stack(STONE, 5);
    inv.items[0] = stack(STONE, 2);
    shift(&mut inv, &mut menu, 37, CRAFT_SHIFT_BUTTON);
    assert_eq!(size_of(&menu.grid[0]), 7);
    assert!(inv.items[0].is_none());

    // setting off (or any client that sends the vanilla button 0): the stone goes to the hotbar, the grid is not looked at
    let (mut inv, mut menu) = table();
    menu.grid[0] = stack(STONE, 5);
    inv.items[9] = stack(STONE, 3);
    shift(&mut inv, &mut menu, 10, 0);
    assert_eq!(size_of(&menu.grid[0]), 5, "vanilla leaves the grid alone");
    assert_eq!(inv.items[0].as_ref().map(|s| s.size), Some(3), "vanilla moves the stack between the inventory and the hotbar");
    assert!(inv.items[9].is_none());
}

#[test]
fn grid_and_player_menu_shift_clicks_are_unchanged() {
    // a shift-click on a grid stack goes to the inventory (vanilla), even with the grid button
    let (mut inv, mut menu) = table();
    menu.grid[0] = stack(STONE, 5);
    shift(&mut inv, &mut menu, 1, CRAFT_SHIFT_BUTTON);
    assert!(menu.grid[0].is_none());
    assert_eq!(inv.items[9].as_ref().map(|s| s.size), Some(5));

    // the player's own menu with the vanilla button: main to hotbar, the 2x2 grid untouched
    let (mut inv, mut menu) = player();
    inv.items[9] = stack(STONE, 3);
    shift(&mut inv, &mut menu, 9, 0);
    assert_eq!(inv.items[0].as_ref().map(|s| s.size), Some(3));
    assert!(menu.grid.iter().all(|g| g.is_none()));
}

fn player() -> (PlayerInventory, PlayerMenu) {
    (PlayerInventory::default(), PlayerMenu::new(MenuKind::Player))
}

#[test]
fn the_player_menu_grid_button_fills_the_2x2_grid_first() {
    // an empty grid takes the whole stack in slot 1; the hotbar stays empty
    let (mut inv, mut menu) = player();
    inv.items[9] = stack(STONE, 16);
    shift(&mut inv, &mut menu, 9, CRAFT_SHIFT_BUTTON);
    assert_eq!(menu.grid[0].as_ref().map(|s| (s.id, s.size)), Some((STONE, 16)));
    assert!(inv.items[9].is_none() && inv.items[0].is_none());

    // merges into the matching stack; the rest (over 64) takes the next free grid slot
    let (mut inv, mut menu) = player();
    menu.grid[0] = stack(STONE, 60);
    inv.items[9] = stack(STONE, 10);
    shift(&mut inv, &mut menu, 9, CRAFT_SHIFT_BUTTON);
    assert_eq!(size_of(&menu.grid[0]), 64);
    assert_eq!(size_of(&menu.grid[1]), 6, "the rest takes the next free grid slot");
    assert!(inv.items[9].is_none() && inv.items[0].is_none());

    // a hotbar stack (slot 36) fills the grid too; a full grid sends the stack to the main inventory (vanilla)
    let (mut inv, mut menu) = player();
    inv.items[0] = stack(STONE, 2);
    shift(&mut inv, &mut menu, 36, CRAFT_SHIFT_BUTTON);
    assert_eq!(size_of(&menu.grid[0]), 2);
    let (mut inv, mut menu) = player();
    for i in 0..4 {
        menu.grid[i] = stack(GRASS, 1);
    }
    inv.items[0] = stack(STONE, 2);
    shift(&mut inv, &mut menu, 36, CRAFT_SHIFT_BUTTON);
    assert_eq!(inv.items[9].as_ref().map(|s| s.size), Some(2), "grid full: vanilla move");
    assert!(inv.items[0].is_none());
}

#[test]
fn in_the_player_menu_armour_keeps_priority_and_the_grid_and_armour_slots_stay_vanilla() {
    // an iron helmet (306) goes to the free helmet slot, not the grid
    let (mut inv, mut menu) = player();
    inv.items[9] = stack(306, 1);
    shift(&mut inv, &mut menu, 9, CRAFT_SHIFT_BUTTON);
    assert!(menu.grid.iter().all(|g| g.is_none()), "the grid is not used");
    assert!(inv.armor[3].is_some(), "the helmet slot got it");

    // with the helmet slot taken, a second helmet goes to the grid
    inv.items[9] = stack(306, 1);
    shift(&mut inv, &mut menu, 9, CRAFT_SHIFT_BUTTON);
    assert_eq!(menu.grid[0].as_ref().map(|s| s.id), Some(306));

    // a grid stack and an armour slot shift-click out to the inventory (vanilla), with the button too
    let (mut inv, mut menu) = player();
    menu.grid[0] = stack(STONE, 5);
    shift(&mut inv, &mut menu, 1, CRAFT_SHIFT_BUTTON);
    assert!(menu.grid[0].is_none());
    assert_eq!(inv.items[9].as_ref().map(|s| s.size), Some(5));
}

/// The server's side: the menu works in the server's world, and the grid shift-click is answered only while that world has `craft_shift_grid`.
fn shift_in_world(inv: &mut PlayerInventory, menu: &mut PlayerMenu, world: &mut mc_core::world::World, id: i32, button: i32) {
    let mut m = Menu { inv, menu, creative: false, events: Vec::new(), world: Some(world) };
    m.click(id, button, 1);
}

#[test]
fn a_server_without_the_switch_ignores_the_grid_button_and_one_with_it_serves_it() {
    // off (the world's default, vanilla): button 2 of a shift-click does nothing in 1.6.4
    let mut world = mc_core::world::World::new(true);
    assert!(!world.craft_shift_grid);
    let (mut inv, mut menu) = table();
    inv.items[9] = stack(STONE, 16);
    shift_in_world(&mut inv, &mut menu, &mut world, 10, CRAFT_SHIFT_BUTTON);
    assert!(menu.grid.iter().all(Option::is_none), "the grid stays empty");
    assert_eq!(size_of(&inv.items[9]), 16, "the stack stays where it was");
    // on: the grid takes it
    world.craft_shift_grid = true;
    shift_in_world(&mut inv, &mut menu, &mut world, 10, CRAFT_SHIFT_BUTTON);
    assert_eq!(size_of(&menu.grid[0]), 16);
    assert!(inv.items[9].is_none());
}
