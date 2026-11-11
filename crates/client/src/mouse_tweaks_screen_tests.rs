//! MOUSETWEAKS on a real container screen: the press, drag and wheel paths of `container.rs` (everything they do besides reading the mouse and the keys)
//! over a chest window of a server game. The clicks the player queues for the server are replayed on a copy of the window as the server runs them
//! (`handleInventoryMenuClickSlot`): each must give the result the client predicted, and the two windows must end equal.

use crate::container::Container;
use crate::container_screens::ContainerScreen;
use crate::mouse_tweaks::{Config, WheelMode};
use crate::player::{NetOut, OpenContainer, SandboxPlayer, SharedPlayer};
use mc_core::inventory::PlayerInventory;
use mc_core::item::ItemStack;
use mc_core::menu::{Menu, MenuKind};
use mc_core::world::chests::ChestInventory;
use std::{cell::RefCell, rc::Rc};

const ON: Config = Config { collect: true, shift_drag: true, wheel: WheelMode::DownOut };

fn stack(id: i32, n: i32) -> Option<ItemStack> {
    Some(ItemStack::new(id, n, 0))
}

/// A server game with a 27-slot chest open and an empty inventory.
fn chest_screen() -> (SharedPlayer, ContainerScreen) {
    let mut p = SandboxPlayer::new();
    p.creative = false;
    p.net = true;
    p.inv = PlayerInventory::default();
    let mut o = OpenContainer::new(MenuKind::Chest(ChestInventory { parts: vec![(0, 0, 0)], name: "container.chest", size: 27 }), "container.chest");
    o.network_id = 3;
    p.open = Some(o);
    let player = Rc::new(RefCell::new(p));
    let mut screen = ContainerScreen::new(player.clone());
    screen.st().init(320, 240);
    (player, screen)
}

fn put_chest(p: &SharedPlayer, i: usize, s: Option<ItemStack>) {
    p.borrow_mut().open.as_mut().unwrap().menu.grid[i] = s;
}

fn chest_slot(p: &SharedPlayer, i: usize) -> Option<(i32, i32)> {
    p.borrow().open_slot(i).map(|s| (s.id, s.size))
}

/// The middle of a slot in screen pixels.
fn center(s: &ContainerScreen, i: usize) -> (i32, i32) {
    let (x, y) = s.slot_pos(i);
    (s.st_ref().x + x + 8, s.st_ref().y + y + 8)
}

fn clicks(p: &SharedPlayer) -> Vec<(i32, i32, i32)> {
    p.borrow().net_out.iter().filter_map(|n| if let NetOut::Click { slot, click_data, action, .. } = n { Some((*slot, *click_data, *action)) } else { None }).collect()
}

/// What `container_mouse_clicked` does for a left press with an empty cursor on slot `i`: judge, vanilla's click, then the tweak's start.
fn press(s: &mut ContainerScreen, cfg: Config, i: usize, shift: bool) {
    let ok = s.mt_press_ok(i);
    s.st().mt.stop();
    s.click_slot(Some(i), i as i32, 0, if shift { 1 } else { 0 });
    if ok && (cfg.collect || cfg.shift_drag) {
        let at = center(s, i);
        s.mt_pressed(cfg, Some(i), shift, at);
    }
}

fn drag_to(s: &mut ContainerScreen, cfg: Config, i: usize, shift: bool) {
    let at = center(s, i);
    s.mt_drag(cfg, at, shift);
}

/// The server's side of the clicks: replayed on the window as it was, each must answer what the client predicted, and the end must be the client's.
fn replay(before: &(PlayerInventory, mc_core::menu::PlayerMenu), p: &SandboxPlayer) {
    let (mut inv, mut menu) = before.clone();
    for n in &p.net_out {
        if let NetOut::Click { slot, click_data, action, item, .. } = n {
            let mut m = Menu { inv: &mut inv, menu: &mut menu, creative: false, events: Vec::new(), world: None };
            let got = m.click(*slot, *click_data, *action);
            let key = |s: &Option<ItemStack>| s.as_ref().map(|s| (s.id, s.size, s.metadata));
            assert_eq!(key(&got), key(item), "the server's result of click {slot}/{click_data}/{action} differs from the prediction (a 106 refusal and a resync)");
        }
    }
    let o = p.open.as_ref().unwrap();
    for s in 0..menu.slots() {
        let key = |x: Option<&ItemStack>| x.map(|s| (s.id, s.size));
        assert_eq!(key(mc_core::menu::slot_of(&inv, &menu, s)), key(mc_core::menu::slot_of(&p.inv, &o.menu, s)), "slot {s}: the windows differ");
    }
    assert_eq!(inv.cursor.as_ref().map(|c| c.size), p.inv.cursor.as_ref().map(|c| c.size));
}

fn snapshot(p: &SharedPlayer) -> (PlayerInventory, mc_core::menu::PlayerMenu) {
    let p = p.borrow();
    (p.inv.clone(), p.open.as_ref().unwrap().menu.clone())
}

#[test]
fn a_press_and_drag_over_three_same_kind_slots_sends_six_clicks_and_the_cursor_holds_the_sum() {
    let (p, mut s) = chest_screen();
    for i in 0..3 {
        put_chest(&p, i, stack(1, 10));
    }
    put_chest(&p, 3, stack(3, 5));
    let before = snapshot(&p);
    press(&mut s, ON, 0, false);
    assert_eq!(s.st_ref().mt.kind, Some(crate::mouse_tweaks::DragKind::Collect));
    for i in 1..4 {
        drag_to(&mut s, ON, i, false);
    }
    // 1 vanilla pickup, 2 clicks for each of the two same-kind slots, none for the dirt
    assert_eq!(clicks(&p).len(), 1 + 2 * 2);
    assert_eq!(p.borrow().inv.cursor.as_ref().map(|c| (c.id, c.size)), Some((1, 30)));
    assert_eq!((chest_slot(&p, 0), chest_slot(&p, 1), chest_slot(&p, 2), chest_slot(&p, 3)), (None, None, None, Some((3, 5))));
    // going back over an emptied slot sends nothing
    let n = clicks(&p).len();
    drag_to(&mut s, ON, 1, false);
    assert_eq!(clicks(&p).len(), n);
    replay(&before, &p.borrow());
}

#[test]
fn a_fast_jump_between_far_slots_visits_the_slots_between_and_stops_when_the_cursor_is_full() {
    let (p, mut s) = chest_screen();
    for i in 0..9 {
        put_chest(&p, i, stack(1, 10));
    }
    let before = snapshot(&p);
    press(&mut s, ON, 0, false);
    // one motion event from the first slot of the row to its last
    drag_to(&mut s, ON, 8, false);
    // 10 in hand + 5 more stacks of 10 = 60; the next would not fit (70 > 64) and stays
    assert_eq!(p.borrow().inv.cursor.as_ref().map(|c| c.size), Some(60));
    assert_eq!((chest_slot(&p, 5), chest_slot(&p, 6), chest_slot(&p, 8)), (None, Some((1, 10)), Some((1, 10))));
    assert_eq!(clicks(&p).len(), 1 + 2 * 5);
    replay(&before, &p.borrow());
}

#[test]
fn a_shift_drag_over_a_row_shift_clicks_each_slot_once() {
    let (p, mut s) = chest_screen();
    for i in 0..4 {
        put_chest(&p, i, stack(1 + i as i32, 10));
    }
    let before = snapshot(&p);
    press(&mut s, ON, 0, true);
    assert_eq!(s.st_ref().mt.kind, Some(crate::mouse_tweaks::DragKind::Shift));
    drag_to(&mut s, ON, 3, true);
    // back and forth: revisits are ignored
    drag_to(&mut s, ON, 0, true);
    drag_to(&mut s, ON, 3, true);
    let c = clicks(&p);
    assert_eq!(c, vec![(0, 0, 1), (1, 0, 1), (2, 0, 1), (3, 0, 1)]);
    assert!((0..4).all(|i| chest_slot(&p, i).is_none()));
    replay(&before, &p.borrow());
}

#[test]
fn a_shift_drag_stops_while_shift_is_up_and_a_full_target_sends_nothing() {
    let (p, mut s) = chest_screen();
    for i in 0..3 {
        put_chest(&p, i, stack(1, 10));
    }
    press(&mut s, ON, 0, true);
    drag_to(&mut s, ON, 1, false);
    assert_eq!(clicks(&p).len(), 1, "Shift is up: only vanilla's press");
    assert_eq!(chest_slot(&p, 1), Some((1, 10)));
    // the player's inventory is full: the shift-click cannot move anything, so no packet
    let (p, mut s) = chest_screen();
    for i in 0..3 {
        put_chest(&p, i, stack(1, 10));
    }
    for i in 0..36 {
        p.borrow_mut().inv.items[i] = stack(3, 64);
    }
    press(&mut s, ON, 0, true);
    let n = clicks(&p).len();
    drag_to(&mut s, ON, 2, true);
    assert_eq!(clicks(&p).len(), n);
}

#[test]
fn with_the_master_off_nothing_but_vanillas_press_happens() {
    let (p, mut s) = chest_screen();
    for i in 0..3 {
        put_chest(&p, i, stack(1, 10));
    }
    press(&mut s, Config::OFF, 0, false);
    assert_eq!(s.st_ref().mt.kind, None);
    drag_to(&mut s, Config::OFF, 1, false);
    drag_to(&mut s, Config::OFF, 2, false);
    assert_eq!(clicks(&p), vec![(0, 0, 0)]);
    // a drag already running stops moving when the setting goes off
    let (p, mut s) = chest_screen();
    for i in 0..3 {
        put_chest(&p, i, stack(1, 10));
    }
    press(&mut s, ON, 0, false);
    drag_to(&mut s, Config::OFF, 1, false);
    assert_eq!(clicks(&p).len(), 1);
}

#[test]
fn a_press_on_an_empty_slot_or_with_a_stack_in_hand_starts_no_drag() {
    let (p, mut s) = chest_screen();
    put_chest(&p, 1, stack(1, 10));
    press(&mut s, ON, 0, false);
    assert_eq!(s.st_ref().mt.kind, None, "nothing was picked up");
    // with a stack in hand vanilla's own drag handles the gesture (`mt_press_ok` is only asked with an empty cursor by the screen)
    p.borrow_mut().inv.cursor = stack(1, 3);
    s.st().mt.stop();
    let n = clicks(&p).len();
    drag_to(&mut s, ON, 1, false);
    assert_eq!(clicks(&p).len(), n, "no drag, no clicks");
}

#[test]
fn an_emptied_cursor_ends_a_collect_drag() {
    let (p, mut s) = chest_screen();
    put_chest(&p, 0, stack(1, 10));
    put_chest(&p, 1, stack(1, 10));
    press(&mut s, ON, 0, false);
    p.borrow_mut().inv.cursor = None;
    drag_to(&mut s, ON, 1, false);
    assert_eq!(s.st_ref().mt.kind, None);
}

#[test]
fn the_wheel_moves_one_item_out_or_in_by_its_setting() {
    let (p, mut s) = chest_screen();
    p.borrow_mut().inv.items[9] = stack(1, 5); // the first main slot: window slot 27
    let before = snapshot(&p);
    s.st().hovered = Some(27);
    // down moves one out into the chest
    s.mt_wheel(ON, -1);
    assert_eq!((chest_slot(&p, 0), chest_slot(&p, 27)), (Some((1, 1)), Some((1, 4))));
    assert_eq!(clicks(&p).len(), 3);
    // two notches: two more
    s.mt_wheel(ON, -2);
    assert_eq!((chest_slot(&p, 0), chest_slot(&p, 27)), (Some((1, 3)), Some((1, 2))));
    // up brings one back
    s.mt_wheel(ON, 1);
    assert_eq!((chest_slot(&p, 0), chest_slot(&p, 27)), (Some((1, 2)), Some((1, 3))));
    assert!(p.borrow().inv.cursor.is_none());
    replay(&before, &p.borrow());
    // "Up Moves Out" turns it round
    let up = Config { wheel: WheelMode::UpOut, ..ON };
    s.mt_wheel(up, 1);
    assert_eq!(chest_slot(&p, 27), Some((1, 2)));
    // Off, and an item in hand: nothing
    let n = clicks(&p).len();
    s.mt_wheel(Config { wheel: WheelMode::Off, ..ON }, -1);
    p.borrow_mut().inv.cursor = stack(1, 1);
    s.mt_wheel(ON, -1);
    assert_eq!(clicks(&p).len(), n);
}

#[test]
fn a_wheel_notch_that_has_no_room_sends_nothing() {
    let (p, mut s) = chest_screen();
    for i in 0..27 {
        put_chest(&p, i, stack(3, 64));
    }
    p.borrow_mut().inv.items[9] = stack(1, 5);
    s.st().hovered = Some(27);
    s.mt_wheel(ON, -3);
    assert!(clicks(&p).is_empty());
    // over an empty slot or none
    s.st().hovered = Some(28);
    s.mt_wheel(ON, 1);
    s.st().hovered = None;
    s.mt_wheel(ON, -1);
    assert!(clicks(&p).is_empty());
}

#[test]
fn the_wheel_never_touches_a_result_slot() {
    let mut p = SandboxPlayer::new();
    p.creative = false;
    p.net = true;
    p.inv = PlayerInventory::default();
    let mut o = OpenContainer::new(MenuKind::CraftingTable(0, 0, 0), "container.crafting");
    o.network_id = 2;
    p.open = Some(o);
    p.inv.items[9] = stack(5, 4);
    let player = Rc::new(RefCell::new(p));
    let mut s = ContainerScreen::new(player.clone());
    s.st().init(320, 240);
    player.borrow_mut().open.as_mut().unwrap().menu.result = stack(5, 4);
    s.st().hovered = Some(0);
    s.mt_wheel(ON, -1);
    s.mt_wheel(ON, 1);
    assert!(clicks(&player).is_empty());
    assert!(!s.mt_press_ok(0), "a drag cannot start on the output");
}
