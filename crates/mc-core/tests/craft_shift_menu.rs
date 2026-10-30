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

    // the player's own menu has the 2x2 grid only: the button makes no difference there (vanilla, from main to hotbar)
    let mut inv = PlayerInventory::default();
    let mut menu = PlayerMenu::new(MenuKind::Player);
    inv.items[9] = stack(STONE, 3);
    shift(&mut inv, &mut menu, 9, CRAFT_SHIFT_BUTTON);
    assert_eq!(inv.items[0].as_ref().map(|s| s.size), Some(3));
    assert!(menu.grid.iter().all(|g| g.is_none()));
}
