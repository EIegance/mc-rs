//! ENCH-5: the enchanting rework's anvil in `PlayerMenu` / `Menu` (docs/extensions/enchanting-rework-design.md 5, 2.3): the result slot
//! follows `ench_ext::anvil` (no 40-level refusal), the take consumes exactly the quoted levels and material units, a refusal is told
//! once, a forged result slot is never taken, the preview of a client menu equals the server's validation, and the extension off is
//! vanilla's `updateResult`.

use mc_core::anvil;
use mc_core::ench_ext::repair::RepairState;
use mc_core::ench_ext::{notice, EnchConfig};
use mc_core::enchant::{add_enchantment, add_stored_enchantment};
use mc_core::inventory::PlayerInventory;
use mc_core::item::ItemStack;
use mc_core::menu::{EnchExt, Menu, MenuEvent, MenuKind, PlayerMenu};
use mc_core::world::World;
use std::sync::Arc;

const DIAMOND_PICKAXE: i32 = 278;
const DIAMOND: i32 = 264;
const BOOK: i32 = 403;
const EFFICIENCY: i32 = 32;
const UNBREAKING: i32 = 34;
const FORTUNE: i32 = 35;

struct Rig {
    inv: PlayerInventory,
    menu: PlayerMenu,
}

fn rig(ext: bool, client: bool) -> Rig {
    let mut menu = PlayerMenu::new(MenuKind::Anvil(0, 0, 0));
    menu.client = client;
    if ext {
        menu.ench_ext = Some(EnchExt { cfg: Arc::new(EnchConfig::default()), capable: true });
    }
    Rig { inv: PlayerInventory::default(), menu }
}

impl Rig {
    fn run<R>(&mut self, creative: bool, xp: i32, f: impl FnOnce(&mut Menu) -> R) -> (R, Vec<MenuEvent>) {
        self.menu.anvil.xp_level = xp;
        let mut m = Menu { inv: &mut self.inv, menu: &mut self.menu, creative, events: Vec::new(), world: None };
        let r = f(&mut m);
        (r, m.events)
    }

    fn put(&mut self, left: Option<ItemStack>, right: Option<ItemStack>, xp: i32) -> Vec<MenuEvent> {
        let mut all = Vec::new();
        for (slot, it) in [(0, left), (1, right)] {
            let (_, e) = self.run(false, xp, |m| m.set_item(slot, it));
            all.extend(e);
        }
        all
    }

    fn take(&mut self, creative: bool, xp: i32) -> (Option<ItemStack>, Vec<MenuEvent>) {
        let (_, e) = self.run(creative, xp, |m| {
            m.click(2, 0, 0);
        });
        (self.inv.cursor.take(), e)
    }
}

fn tool(damage: i32, ench: &[(i32, i32)]) -> ItemStack {
    let mut s = ItemStack::new(DIAMOND_PICKAXE, 1, damage);
    for &(e, l) in ench {
        add_enchantment(&mut s, e, l);
    }
    s
}

fn heavy(damage: i32) -> ItemStack {
    tool(damage, &[(EFFICIENCY, 5), (UNBREAKING, 3), (FORTUNE, 3)])
}

fn book(ench: &[(i32, i32)]) -> ItemStack {
    let mut s = ItemStack::new(BOOK, 1, 0);
    for &(e, l) in ench {
        add_stored_enchantment(&mut s, e, l);
    }
    s
}

fn levels_taken(events: &[MenuEvent]) -> Vec<i32> {
    events.iter().filter_map(|e| if let MenuEvent::AddLevels(n) = e { Some(*n) } else { None }).collect()
}

fn notices(events: &[MenuEvent]) -> Vec<(u8, String)> {
    events.iter().filter_map(|e| if let MenuEvent::EnchantNotice { code, text } = e { Some((*code, text.clone())) } else { None }).collect()
}

fn same(a: &Option<ItemStack>, b: &Option<ItemStack>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.id == b.id && a.size == b.size && a.metadata == b.metadata && World::item_nbt_matches(a.nbt.as_ref(), b.nbt.as_ref()),
        _ => false,
    }
}

#[test]
fn the_take_consumes_exactly_the_quoted_units_and_levels() {
    let mut r = rig(true, false);
    r.put(Some(heavy(1561)), Some(ItemStack::new(DIAMOND, 64, 0)), 30);
    assert_eq!(r.menu.anvil.repair_cost, 4);
    assert_eq!(r.menu.anvil.min_repair_item_count, 7);
    let result = r.menu.grid[2].clone().expect("a result");
    assert_eq!(result.metadata, 0);
    let (taken, events) = r.take(false, 30);
    assert!(same(&taken, &Some(result)), "the cursor holds the quoted result");
    assert_eq!(levels_taken(&events), vec![-4]);
    assert!(r.menu.grid[0].is_none());
    assert_eq!(r.menu.grid[1].as_ref().map(|s| s.size), Some(57), "64 - 7 diamonds");
    assert!(events.iter().any(|e| matches!(e, MenuEvent::AnvilUsed { .. })), "the 12 % wear roll is vanilla's");
    assert_eq!(RepairState::read(taken.as_ref().unwrap()).repair_debt, 1_000_000);
}

#[test]
fn a_player_without_the_levels_takes_nothing_and_nothing_is_consumed() {
    let mut r = rig(true, false);
    r.put(Some(heavy(1561)), Some(ItemStack::new(DIAMOND, 64, 0)), 3);
    let (taken, events) = r.take(false, 3);
    assert!(taken.is_none());
    assert!(levels_taken(&events).is_empty());
    assert!(r.menu.grid[0].is_some() && r.menu.grid[1].as_ref().map(|s| s.size) == Some(64) && r.menu.grid[2].is_some());
    // creative needs none and pays none
    let (taken, events) = r.take(true, 0);
    assert!(taken.is_some());
    assert!(levels_taken(&events).is_empty());
    assert_eq!(r.menu.grid[1].as_ref().map(|s| s.size), Some(57));
}

#[test]
fn a_forged_result_slot_is_never_taken() {
    let mut r = rig(true, false);
    r.put(Some(heavy(1561)), Some(ItemStack::new(DIAMOND, 64, 0)), 30);
    let mut forged = r.menu.grid[2].clone().unwrap();
    forged.size = 1;
    add_enchantment(&mut forged, 16, 5);
    r.menu.grid[2] = Some(forged);
    let (taken, events) = r.take(false, 30);
    assert!(taken.is_none() && levels_taken(&events).is_empty());
    assert_eq!(r.menu.grid[1].as_ref().map(|s| s.size), Some(64));
}

#[test]
fn rename_only_takes_one_level_and_no_material_and_keeps_the_history() {
    let mut r = rig(true, false);
    let mut l = heavy(0);
    RepairState { repair_debt: 3_000_000, merge_debt: 1_000_000, merge_count: 1 }.write(&mut l);
    r.put(Some(l.clone()), None, 60);
    let (_, ev) = r.run(false, 60, |m| m.anvil_set_item_name("Digger"));
    let _ = ev;
    // the flat anvil.rename-cost (1), whatever the item and its prior work
    assert_eq!(r.menu.anvil.repair_cost, 1);
    let (taken, events) = r.take(false, 60);
    let taken = taken.unwrap();
    assert_eq!(anvil::custom_hover_name(&taken).as_deref(), Some("Digger"));
    assert_eq!(anvil::repair_cost(&taken), anvil::repair_cost(&l), "a rename adds no prior work");
    assert_eq!(levels_taken(&events), vec![-1]);
    assert_eq!(RepairState::read(&taken), RepairState::read(&l), "a rename never touches the history");
    assert!(r.menu.grid[1].is_none());
}

#[test]
fn a_book_operation_above_39_levels_is_offered_and_payable() {
    let mut r = rig(true, false);
    let mut l = tool(0, &[(EFFICIENCY, 5), (UNBREAKING, 3)]);
    anvil::set_repair_cost(&mut l, 61);
    let b = book(&[(FORTUNE, 3)]);
    // vanilla refuses it
    let mut v = rig(false, false);
    v.put(Some(l.clone()), Some(b.clone()), 100);
    assert!(v.menu.grid[2].is_none(), "vanilla: Too Expensive");
    let events = r.put(Some(l), Some(b), 100);
    let cost = r.menu.anvil.repair_cost;
    assert!(cost >= 40 && r.menu.grid[2].is_some());
    // property 0 is told with the real cost
    assert!(events.iter().any(|e| matches!(e, MenuEvent::AnvilExt { levels, result: Some(_), .. } if *levels == cost)));
    let (poor, _) = r.take(false, cost - 1);
    assert!(poor.is_none());
    let (taken, ev) = r.take(false, cost);
    assert!(taken.is_some());
    assert_eq!(levels_taken(&ev), vec![-cost]);
    assert!(r.menu.grid[1].is_none(), "the book is consumed whole");
}

#[test]
fn an_item_merge_consumes_the_donor_and_records_the_merge() {
    let mut r = rig(true, false);
    r.put(Some(tool(0, &[(EFFICIENCY, 3)])), Some(tool(0, &[(UNBREAKING, 2)])), 30);
    let (taken, _) = r.take(false, 30);
    let taken = taken.unwrap();
    let s = RepairState::read(&taken);
    assert_eq!((s.merge_count, s.merge_debt), (1, 1_000_000));
    assert!(r.menu.grid[1].is_none());
}

#[test]
fn a_refusal_is_told_once_and_again_after_it_changes() {
    let mut r = rig(true, false);
    let ex = tool(0, &[(EFFICIENCY, 6)]);
    let ev = r.put(Some(ex), Some(book(&[(UNBREAKING, 1)])), 30);
    assert!(r.menu.grid[2].is_none());
    assert_eq!(notices(&ev), vec![(notice::BOOK, "Enchanted books cannot be applied to exceptional items".to_string())], "told once, not at every recomputation");
    let (_, ev) = r.run(false, 30, |m| m.anvil_set_item_name("x"));
    assert!(notices(&ev).is_empty(), "unchanged refusal: silent");
    // fixing the inputs clears it; the same refusal later is news again
    r.put(Some(tool(0, &[(EFFICIENCY, 3)])), Some(book(&[(UNBREAKING, 1)])), 30);
    assert!(r.menu.grid[2].is_some());
    let ev = r.put(Some(tool(0, &[(EFFICIENCY, 6)])), Some(book(&[(UNBREAKING, 1)])), 30);
    assert_eq!(notices(&ev).len(), 1);
}

#[test]
fn the_extension_off_is_vanillas_update_result() {
    let mut rng = 7u64;
    let mut next = |n: u64| {
        rng ^= rng >> 12;
        rng ^= rng << 25;
        rng ^= rng >> 27;
        rng.wrapping_mul(0x2545_F491_4F6C_DD1D) % n
    };
    for i in 0..2000 {
        let l = tool(next(1500) as i32, &[(EFFICIENCY, 1 + next(5) as i32)]);
        let rr = match next(3) {
            0 => ItemStack::new(DIAMOND, 1 + next(64) as i32, 0),
            1 => tool(next(1500) as i32, &[(UNBREAKING, 1 + next(3) as i32)]),
            _ => book(&[(FORTUNE, 1 + next(3) as i32)]),
        };
        let mut r = rig(false, false);
        r.menu.anvil.item_name = if next(2) == 0 { None } else { Some("n".into()) };
        let ev = r.put(Some(l.clone()), Some(rr.clone()), 50);
        let mut st = anvil::AnvilState { item_name: r.menu.anvil.item_name.clone(), ..Default::default() };
        let (want, _) = anvil::update_result(&mut st, &Some(l), &Some(rr), false);
        assert!(same(&r.menu.grid[2], &want), "case {i}");
        assert_eq!(r.menu.anvil.repair_cost, st.repair_cost, "case {i}");
        assert!(!ev.iter().any(|e| matches!(e, MenuEvent::AnvilExt { .. } | MenuEvent::EnchantNotice { .. })), "case {i}: off sends nothing of the extension");
        assert!(r.menu.anvil.last_notice.is_none());
    }
}

#[test]
fn preview_equals_validation_for_10000_random_states() {
    // the Rust client's menu (`client`) and the server's one, filled with the same synced slots, agree on the result, the cost and the units
    let mut seed = 99u64;
    let mut next = |n: u64| {
        seed ^= seed >> 12;
        seed ^= seed << 25;
        seed ^= seed >> 27;
        seed.wrapping_mul(0x2545_F491_4F6C_DD1D) % n
    };
    for i in 0..10_000 {
        let mut ench = vec![];
        for (id, max) in [(EFFICIENCY, 6u64), (UNBREAKING, 4), (FORTUNE, 3)] {
            if next(2) == 0 {
                ench.push((id, 1 + next(max) as i32));
            }
        }
        let mut l = tool(next(1562) as i32, &ench);
        if next(3) == 0 {
            RepairState { repair_debt: next(9_000_000) as i32, merge_debt: next(3_000_000) as i32, merge_count: next(4) as i32 }.write(&mut l);
        }
        if next(3) == 0 {
            anvil::set_repair_cost(&mut l, next(70) as i32);
        }
        let rr = match next(5) {
            0 => None,
            1 | 2 => Some(ItemStack::new(DIAMOND, 1 + next(64) as i32, 0)),
            3 => Some(tool(next(1562) as i32, &[(UNBREAKING, 1 + next(3) as i32)])),
            _ => Some(book(&[(FORTUNE, 1 + next(3) as i32)])),
        };
        let name = [None, Some("A"), Some("")][next(3) as usize];
        let xp = next(100) as i32;
        let mut server = rig(true, false);
        let mut client = rig(true, true);
        for r in [&mut server, &mut client] {
            r.menu.anvil.item_name = name.map(str::to_string);
            r.put(Some(l.clone()), rr.clone(), xp);
        }
        assert!(same(&server.menu.grid[2], &client.menu.grid[2]), "case {i}");
        assert_eq!(server.menu.anvil.repair_cost, client.menu.anvil.repair_cost, "case {i}");
        assert_eq!(server.menu.anvil.min_repair_item_count, client.menu.anvil.min_repair_item_count, "case {i}");
        // and both equal the pure function the menu calls
        let cfg = EnchConfig::default();
        let (_, out) = mc_core::ench_ext::anvil::update(&cfg, &l, rr.as_ref(), &name.map(str::to_string), false, xp);
        assert!(same(&server.menu.grid[2], &out.result), "case {i}");
        assert_eq!(server.menu.anvil.repair_cost, out.levels, "case {i}");
    }
}

#[test]
fn a_free_rename_can_still_be_taken() {
    // E2 (ENCH-FIX-1122): anvil.rename-cost=0 showed the renamed item but the take refused a zero cost
    let mut r = rig(true, false);
    r.menu.ench_ext = Some(EnchExt { cfg: Arc::new(EnchConfig { anvil_rename_cost: 0, ..EnchConfig::default() }), capable: true });
    r.put(Some(heavy(0)), None, 0);
    r.run(false, 0, |m| m.anvil_set_item_name("Free"));
    assert_eq!(r.menu.anvil.repair_cost, 0);
    assert!(r.menu.grid[2].is_some(), "the renamed item is offered");
    let (taken, _) = r.take(false, 0);
    assert_eq!(anvil::custom_hover_name(&taken.expect("taken")).as_deref(), Some("Free"));
    assert!(r.menu.grid[0].is_none() && r.menu.grid[2].is_none());
}
