//! `HorseMenu.quickMoveItem` of a donkey whose chest is gone: the horse's inventory still has 17 slots (`getSize()`) while the menu
//! has only the saddle and the armour slot (`dropChest` cleared the chest flag). Java moves with `getSize()` as the bound, so the
//! range runs over player slots as if they were the horse's; the port used to panic ("not ported").

use mc_core::inventory::PlayerInventory;
use mc_core::item::ItemStack;
use mc_core::menu::{HorseCtx, Menu, MenuKind, PlayerMenu};

fn shift(inv: &mut PlayerInventory, menu: &mut PlayerMenu, slot: i32) {
    let mut m = Menu { inv, menu, creative: false, events: Vec::new(), world: None };
    m.click(slot, 0, 1);
}

fn menu() -> (PlayerInventory, PlayerMenu) {
    let ctx = HorseCtx { horse: 1, armor: false, size: 17, chest: false };
    (PlayerInventory::default(), PlayerMenu::new(MenuKind::Horse(ctx)))
}

#[test]
fn a_low_player_slot_moves_up_from_the_end_as_if_it_were_a_horse_slot() {
    // menu slot 2 is the first main slot: 2 < getSize() (17), so it moves into [17, 38) from the end: the last slot (hotbar 8)
    let (mut inv, mut menu) = menu();
    inv.items[9] = Some(ItemStack::new(1, 5, 0));
    shift(&mut inv, &mut menu, 2);
    assert!(inv.items[9].is_none());
    assert_eq!(inv.items[8].as_ref().map(|s| s.size), Some(5));
}

#[test]
fn a_high_player_slot_moves_into_the_low_ones() {
    // menu slot 17 (inventory 24) is past getSize(): neither the saddle nor the armour takes stone, so it moves into [2, 17)
    let (mut inv, mut menu) = menu();
    inv.items[24] = Some(ItemStack::new(1, 5, 0));
    shift(&mut inv, &mut menu, 17);
    assert!(inv.items[24].is_none());
    assert_eq!(inv.items[9].as_ref().map(|s| s.size), Some(5));
}
