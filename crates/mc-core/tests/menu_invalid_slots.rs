//! `InventoryMenu.onClickSlot` with a slot index outside the menu: `this.slots.get(id)` throws (`IndexOutOfBoundsException`), which on
//! a server kicks the player ("Internal server error", `ConnectionListener.tick`) and in the integrated server crashes it. The port
//! used to ignore such a click. The clicks that vanilla does NOT throw on stay silent: a negative slot before the `get` of modes 0 / 1
//! (`id < 0` returns null), a number key outside 0..8, an unknown mode, the middle click without creative mode, a throw / double click
//! with a slot below 0.

use mc_core::inventory::PlayerInventory;
use mc_core::item::ItemStack;
use mc_core::menu::{Menu, MenuKind, PlayerMenu};
use std::panic::{catch_unwind, AssertUnwindSafe};

fn click(kind: MenuKind, creative: bool, cursor: Option<ItemStack>, id: i32, data: i32, action: i32) -> Result<Option<ItemStack>, String> {
    let mut inv = PlayerInventory::default();
    inv.items[0] = Some(ItemStack::new(4, 10, 0));
    inv.cursor = cursor;
    let mut menu = PlayerMenu::new(kind);
    catch_unwind(AssertUnwindSafe(|| {
        let mut m = Menu { inv: &mut inv, menu: &mut menu, creative, events: Vec::new(), world: None };
        m.click(id, data, action)
    }))
    .map_err(|p| p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default())
}

fn stone() -> Option<ItemStack> {
    Some(ItemStack::new(1, 5, 0))
}

#[test]
fn a_slot_past_the_menu_throws_in_every_mode_that_looks_it_up() {
    // the player's menu has 45 slots; the crafting table's 46
    for (kind, n) in [(MenuKind::Player, 45), (MenuKind::CraftingTable(0, 0, 0), 46)] {
        let throws = |cursor: Option<ItemStack>, creative: bool, id: i32, data: i32, action: i32| {
            let r = click(kind.clone(), creative, cursor, id, data, action);
            let msg = r.expect_err(&format!("slot {id} mode {action} data {data} must throw"));
            assert_eq!(msg, format!("Index {id} out of bounds for length {n}"));
        };
        // modes 0 and 1 (the slot is looked up after the `id < 0` check)
        throws(None, false, n, 0, 0);
        throws(None, false, n + 5, 1, 0);
        throws(None, false, n, 0, 1);
        throws(stone(), false, 1000, 1, 1);
        // mode 2: looked up at once, a negative index too
        throws(None, false, n, 0, 2);
        throws(None, false, -1, 3, 2);
        throws(None, false, -999, 8, 2);
        // mode 3 (creative, empty cursor, id >= 0), mode 4 (empty cursor, id >= 0), mode 6 (id >= 0, even with an empty cursor)
        throws(None, true, n, 0, 3);
        throws(None, false, n, 0, 4);
        throws(None, false, n, 1, 4);
        throws(None, false, n, 0, 6);
        throws(stone(), false, n + 1, 1, 6);
        // mode 5, stage 1 (the second part of a drag): the cursor holds a stack, the stage before was 0 (after the stage 0 of mode 0)
        let mut inv = PlayerInventory { cursor: stone(), ..Default::default() };
        let mut menu = PlayerMenu::new(kind.clone());
        let r = catch_unwind(AssertUnwindSafe(|| {
            let mut m = Menu { inv: &mut inv, menu: &mut menu, creative: false, events: Vec::new(), world: None };
            m.click(-999, 0, 5);
            m.click(n, 1, 5)
        }));
        assert!(r.is_err(), "a drag over slot {n} throws");
        let mut inv = PlayerInventory { cursor: stone(), ..Default::default() };
        let mut menu = PlayerMenu::new(kind.clone());
        let r = catch_unwind(AssertUnwindSafe(|| {
            let mut m = Menu { inv: &mut inv, menu: &mut menu, creative: false, events: Vec::new(), world: None };
            m.click(-999, 0, 5);
            m.click(-999, 1, 5)
        }));
        assert!(r.is_err(), "a drag over slot -999 throws");
    }
}

#[test]
fn what_vanilla_does_not_throw_on_stays_silent() {
    let k = MenuKind::Player;
    // a negative slot (not -999) in modes 0 and 1 returns null before the lookup
    assert!(matches!(click(k.clone(), false, None, -1, 0, 0), Ok(None)));
    assert!(matches!(click(k.clone(), false, None, -5, 1, 1), Ok(None)));
    // -999 with an empty cursor does nothing; with a stack in the cursor it throws it
    assert!(matches!(click(k.clone(), false, None, -999, 0, 0), Ok(None)));
    assert!(matches!(click(k.clone(), false, stone(), -999, 0, 0), Ok(None)));
    // a button other than 0 / 1 in mode 0 / 1 falls through the `else if` chain to nothing; a number key outside 0..8 likewise, mode 7+ too
    assert!(matches!(click(k.clone(), false, None, 500, 2, 0), Ok(None)));
    assert!(matches!(click(k.clone(), false, None, 500, 9, 2), Ok(None)));
    assert!(matches!(click(k.clone(), false, None, 500, -1, 2), Ok(None)));
    assert!(matches!(click(k.clone(), false, None, 500, 0, 7), Ok(None)));
    assert!(matches!(click(k.clone(), false, None, 500, 0, -1), Ok(None)));
    // the middle click needs creative mode and an empty cursor; a drop with a stack in the cursor does nothing; a negative slot in modes 3, 4, 6
    assert!(matches!(click(k.clone(), false, None, 500, 0, 3), Ok(None)));
    assert!(matches!(click(k.clone(), true, stone(), 500, 0, 3), Ok(None)));
    assert!(matches!(click(k.clone(), true, None, -1, 0, 3), Ok(None)));
    assert!(matches!(click(k.clone(), false, stone(), 500, 0, 4), Ok(None)));
    assert!(matches!(click(k.clone(), false, None, -1, 0, 4), Ok(None)));
    assert!(matches!(click(k.clone(), false, None, -1, 0, 6), Ok(None)));
    // a drag outside the stages (stage 1 with no stage 0 before: `dropClickDragging`, no lookup)
    assert!(matches!(click(k.clone(), false, stone(), 500, 1, 5), Ok(None)));
    assert!(matches!(click(k, false, None, 500, 1, 5), Ok(None)));
}

/// `slot.inventory == playerInventory` holds for the armour slots of the player's menu: a number key swaps the hotbar item into the slot
/// when it is allowed there (the port used to take the armour slots for a container's and put the old piece in the first free slot).
#[test]
fn a_number_key_swaps_with_an_armour_slot() {
    let mut inv = PlayerInventory::default();
    // menu slot 6 is the chestplate slot: armor[2]
    inv.armor[2] = Some(ItemStack::new(307, 1, 0));
    inv.items[1] = Some(ItemStack::new(299, 1, 0));
    let mut menu = PlayerMenu::new(MenuKind::Player);
    {
        let mut m = Menu { inv: &mut inv, menu: &mut menu, creative: false, events: Vec::new(), world: None };
        m.click(6, 1, 2);
    }
    assert_eq!(inv.armor[2].as_ref().map(|s| s.id), Some(299), "the leather tunic is worn");
    assert_eq!(inv.items[1].as_ref().map(|s| s.id), Some(307), "the iron chestplate is in the hotbar slot");
    assert!(inv.items.iter().enumerate().all(|(i, s)| i == 1 || s.is_none()), "nothing went to a free slot");
    // an item the slot does not take goes to the first free slot, the worn piece to the hotbar slot
    inv.items[2] = Some(ItemStack::new(260, 5, 0));
    {
        let mut m = Menu { inv: &mut inv, menu: &mut menu, creative: false, events: Vec::new(), world: None };
        m.click(6, 2, 2);
    }
    assert_eq!(inv.items[2].as_ref().map(|s| s.id), Some(299), "the tunic is in the hotbar slot");
    assert!(inv.armor[2].is_none(), "the chestplate slot is empty");
    assert_eq!(inv.items[0].as_ref().map(|s| s.id), Some(260), "the apples went to the first free slot");
}
