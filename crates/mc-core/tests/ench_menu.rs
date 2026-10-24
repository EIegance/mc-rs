//! ENCH-4: the enchanting rework's table in `PlayerMenu` / `Menu` (docs/extensions/enchanting-rework-design.md 2.1 / 2.4): the click order,
//! lapis and levels consumed only on success, every refusal consuming nothing (not a level, not a lapis, not a draw of the menu's
//! Random), books getting no offers, the lapis slot 37 of an ext-capable client (placing, shift-click both ways, close), the
//! inventory lapis of a vanilla client and its window properties, and the extension off being the vanilla menu.

use mc_core::ench_ext::table::{lapis_cost, table_cost, table_required};
use mc_core::ench_ext::{notice, EnchConfig};
use mc_core::inventory::PlayerInventory;
use mc_core::item::ItemStack;
use mc_core::menu::{EnchExt, Menu, MenuEvent, MenuKind, PlayerMenu};
use mc_jvm::JavaRandom;
use std::sync::Arc;

const DIAMOND_PICKAXE: i32 = 278;
const BOOK: i32 = 340;
const SEED: i64 = 4242;

fn lapis(n: i32) -> Option<ItemStack> {
    Some(ItemStack::new(351, n, 4))
}

/// A stack as comparable data: (id, size, damage).
fn st(s: &Option<ItemStack>) -> Option<(i32, i32, i32)> {
    s.as_ref().map(|s| (s.id, s.size, s.metadata))
}

fn lp(n: i32) -> Option<(i32, i32, i32)> {
    Some((351, n, 4))
}

struct Rig {
    inv: PlayerInventory,
    menu: PlayerMenu,
    cfg: Arc<EnchConfig>,
}

/// A table menu with 15 bookshelves (option 3 is always offer level 30) and a pinned Random.
fn rig(ext: Option<bool>, cfg: EnchConfig) -> Rig {
    let cfg = Arc::new(cfg);
    let mut menu = PlayerMenu::new(MenuKind::Enchant(0, 0, 0));
    menu.ench_ext = ext.map(|capable| EnchExt { cfg: cfg.clone(), capable });
    menu.enchant.random = Some(JavaRandom::new(SEED));
    menu.enchant.bookshelves = 15;
    Rig { inv: PlayerInventory::default(), menu, cfg }
}

impl Rig {
    fn run<R>(&mut self, creative: bool, f: impl FnOnce(&mut Menu) -> R) -> (R, Vec<MenuEvent>) {
        let mut m = Menu { inv: &mut self.inv, menu: &mut self.menu, creative, events: Vec::new(), world: None };
        let r = f(&mut m);
        (r, m.events)
    }

    fn put_item(&mut self, id: i32) {
        self.run(false, |m| m.set_item(0, Some(ItemStack::new(id, 1, 0))));
    }

    fn click(&mut self, creative: bool, xp: i32, button: i32) -> (bool, Vec<MenuEvent>) {
        self.run(creative, |m| m.button_click(button, xp))
    }

    /// The next draw of the menu's Random (a clone is not possible: the draw is made on the menu's own Random, so compare twins).
    fn next_long(&self) -> i64 {
        self.menu.enchant.random.as_ref().unwrap().next_long()
    }

    fn enchanted(&self) -> bool {
        self.menu.grid[0].as_ref().is_some_and(|s| s.nbt.as_ref().is_some_and(|t| t.contains("ench") || t.contains("StoredEnchantments")))
    }
}

fn levels_taken(events: &[MenuEvent]) -> Vec<i32> {
    events.iter().filter_map(|e| if let MenuEvent::AddLevels(n) = e { Some(*n) } else { None }).collect()
}

fn notices(events: &[MenuEvent]) -> Vec<(u8, String)> {
    events.iter().filter_map(|e| if let MenuEvent::EnchantNotice { code, text } = e { Some((*code, text.clone())) } else { None }).collect()
}

#[test]
fn the_offer_levels_are_vanillas_and_the_costs_come_from_the_config() {
    let mut r = rig(Some(true), EnchConfig::default());
    r.put_item(DIAMOND_PICKAXE);
    let offers = r.menu.enchant.costs;
    assert!(offers.iter().all(|&c| c > 0), "a diamond pickaxe gets three offers: {offers:?}");
    assert_eq!(offers[2], 30, "15 bookshelves: option 3 is always level 30");
    // the same draws as vanilla's menu: the offers are `required_xp_level` of the unchanged Random
    let mut v = rig(None, EnchConfig::default());
    v.put_item(DIAMOND_PICKAXE);
    assert_eq!(v.menu.enchant.costs, offers);
    assert_eq!(table_cost(&r.cfg, 30), 10);
    assert_eq!(lapis_cost(&r.cfg, 2), 3);
    // both clients are told the offer levels: a vanilla client's own check (`xpLevel >= property`) is then the rework's
    // requirement, an offer of level L needs level L held (only table_cost levels are taken)
    assert_eq!(r.menu.window_costs(), offers);
    let mut vc = rig(Some(false), EnchConfig::default());
    vc.put_item(DIAMOND_PICKAXE);
    assert_eq!(vc.menu.enchant.costs, offers);
    assert_eq!(vc.menu.window_costs(), offers.map(|o| table_required(&vc.cfg, o)));
    assert_eq!(vc.menu.window_costs()[2], 30);
}

#[test]
fn a_click_consumes_levels_and_lapis_only_on_success() {
    let mut r = rig(Some(true), EnchConfig::default());
    r.put_item(DIAMOND_PICKAXE);
    r.run(false, |m| m.set_item(37, lapis(5)));
    assert_eq!(r.menu.lapis.as_ref().map(|s| s.size), Some(5));
    let (ok, events) = r.click(false, 30, 2);
    assert!(ok);
    assert_eq!(levels_taken(&events), vec![-10], "level 30 needs level 30 held but costs 10 levels, not 30");
    assert_eq!(r.menu.lapis.as_ref().map(|s| s.size), Some(2), "option 3 takes 3 lapis");
    assert!(r.enchanted());
    assert_eq!(r.menu.enchant.costs, [0; 3], "vanilla's onContentsChanged: an enchanted item has no offers (and draws nothing)");
    assert!(notices(&events).is_empty());
    // the last lapis empties the slot
    let mut r = rig(Some(true), EnchConfig::default());
    r.put_item(DIAMOND_PICKAXE);
    r.run(false, |m| m.set_item(37, lapis(3)));
    assert!(r.click(false, 30, 2).0);
    assert!(r.menu.lapis.is_none());
}

#[test]
fn every_refusal_consumes_nothing_not_even_a_draw() {
    // (name, setup of the lapis slot, xp level, button, expected notice)
    type Case = (&'static str, Option<ItemStack>, i32, i32, Option<u8>);
    let cases: Vec<Case> = vec![
        ("one level short", lapis(5), 29, 2, Some(notice::LEVELS)),
        ("the cost but not the offer's level", lapis(5), 12, 2, Some(notice::LEVELS)),
        ("two lapis for a three lapis option", lapis(2), 30, 2, Some(notice::LAPIS)),
        ("no lapis", None, 30, 2, Some(notice::LAPIS)),
        ("green dye is not lapis", Some(ItemStack::new(351, 64, 2)), 30, 2, Some(notice::LAPIS)),
    ];
    for (name, slot, xp, button, code) in cases {
        let mut a = rig(Some(true), EnchConfig::default());
        let mut b = rig(Some(true), EnchConfig::default());
        for r in [&mut a, &mut b] {
            r.put_item(DIAMOND_PICKAXE);
            r.menu.lapis = slot.clone();
        }
        let (ok, events) = a.click(false, xp, button);
        assert!(!ok, "{name}");
        assert!(levels_taken(&events).is_empty(), "{name}: no level taken");
        assert_eq!(st(&a.menu.lapis), st(&slot), "{name}: the lapis slot is untouched");
        assert!(!a.enchanted(), "{name}: the item is untouched");
        assert_eq!(a.menu.enchant.costs, b.menu.enchant.costs, "{name}: the offers stay");
        assert_eq!(a.menu.enchant.seed, b.menu.enchant.seed, "{name}: no new seed");
        assert_eq!(a.next_long(), b.next_long(), "{name}: the menu's Random was not drawn from");
        assert_eq!(notices(&events).iter().map(|n| n.0).collect::<Vec<_>>(), code.into_iter().collect::<Vec<_>>(), "{name}");
        assert!(events.iter().all(|e| !matches!(e, MenuEvent::EnchantUpdate { .. })), "{name}: no offers were redrawn");
    }
    // the text of the lapis refusal (chat line for a vanilla client)
    let mut r = rig(Some(true), EnchConfig::default());
    r.put_item(DIAMOND_PICKAXE);
    let (_, events) = r.click(false, 30, 2);
    assert_eq!(notices(&events), vec![(notice::LAPIS, "Not enough lapis lazuli: this option needs 3.".to_string())]);
    // no item, an empty option, a menu without the rework: false, nothing
    let mut r = rig(Some(true), EnchConfig::default());
    r.menu.lapis = lapis(64);
    let (ok, events) = r.click(false, 30, 0);
    assert!(!ok && events.is_empty() && st(&r.menu.lapis) == lp(64));
}

#[test]
fn creative_players_pay_neither_levels_nor_lapis() {
    let mut r = rig(Some(true), EnchConfig::default());
    r.put_item(DIAMOND_PICKAXE);
    let (ok, events) = r.click(true, 0, 2);
    assert!(ok && r.enchanted());
    assert!(levels_taken(&events).is_empty() && r.menu.lapis.is_none() && notices(&events).is_empty());
}

#[test]
fn a_vanilla_client_pays_lapis_from_the_inventory_first_slots_first() {
    let mut r = rig(Some(false), EnchConfig::default());
    r.put_item(DIAMOND_PICKAXE);
    r.inv.items[4] = lapis(1);
    r.inv.items[20] = lapis(2);
    r.inv.items[30] = lapis(10);
    r.inv.items[31] = Some(ItemStack::new(351, 64, 3)); // cocoa beans, not lapis
    let (ok, events) = r.click(false, 30, 2);
    assert!(ok && r.enchanted());
    assert_eq!(levels_taken(&events), vec![-10]);
    assert!(r.inv.items[4].is_none() && r.inv.items[20].is_none(), "slots 4 and 20 are emptied first");
    assert_eq!(r.inv.items[30].as_ref().map(|s| s.size), Some(10), "the third is not needed");
    assert_eq!(r.inv.items[31].as_ref().map(|s| s.size), Some(64));
    // a partial slot: needs 3, has 2 + 2
    let mut r = rig(Some(false), EnchConfig::default());
    r.put_item(DIAMOND_PICKAXE);
    r.inv.items[0] = lapis(2);
    r.inv.items[35] = lapis(2);
    assert!(r.click(false, 30, 2).0);
    assert!(r.inv.items[0].is_none());
    assert_eq!(r.inv.items[35].as_ref().map(|s| s.size), Some(1));
}

#[test]
fn a_vanilla_client_without_enough_lapis_loses_nothing() {
    let mut a = rig(Some(false), EnchConfig::default());
    let mut b = rig(Some(false), EnchConfig::default());
    for r in [&mut a, &mut b] {
        r.put_item(DIAMOND_PICKAXE);
        r.inv.items[2] = lapis(1);
        r.inv.items[33] = lapis(1);
    }
    let (ok, events) = a.click(false, 40, 2);
    assert!(!ok && levels_taken(&events).is_empty());
    assert_eq!(st(&a.inv.items[2]), lp(1));
    assert_eq!(st(&a.inv.items[33]), lp(1));
    assert!(!a.enchanted());
    assert_eq!(a.next_long(), b.next_long());
    assert_eq!(notices(&events).len(), 1, "told why (a chat line for a vanilla client)");
    // the lapis slot a vanilla client does not have: its menu has 37 slots
    assert_eq!(a.menu.slots(), 37);
    assert!(!a.menu.lapis_slot());
}

#[test]
fn books_get_no_offers_and_no_click_succeeds() {
    for capable in [true, false] {
        let mut a = rig(Some(capable), EnchConfig::default());
        let b = rig(Some(capable), EnchConfig::default());
        a.run(false, |m| m.set_item(0, Some(ItemStack::new(BOOK, 1, 0))));
        a.menu.lapis = if capable { lapis(64) } else { None };
        a.inv.items[0] = lapis(64);
        let (_, events) = a.run(false, |m| m.button_click(2, 99));
        assert_eq!(a.menu.enchant.costs, [0; 3], "a book is 'not enchantable' at the extended table");
        assert!(events.is_empty());
        assert_eq!(a.next_long(), b.next_long(), "and no draw is made for it ({capable})");
        assert_eq!(a.menu.window_costs(), [0; 3]);
        assert!(st(&a.inv.items[0]) == lp(64));
    }
    // vanilla: the same book gets offers
    let mut v = rig(None, EnchConfig::default());
    v.run(false, |m| m.set_item(0, Some(ItemStack::new(BOOK, 1, 0))));
    assert!(v.menu.enchant.costs.iter().all(|&c| c > 0));
    // table.books = true brings the vanilla book route back
    let cfg = EnchConfig { table_books: true, ..Default::default() };
    let mut r = rig(Some(true), cfg);
    r.run(false, |m| m.set_item(0, Some(ItemStack::new(BOOK, 1, 0))));
    r.menu.lapis = lapis(3);
    assert!(r.menu.enchant.costs.iter().all(|&c| c > 0));
    assert!(r.click(false, 30, 2).0);
    assert_eq!(r.menu.grid[0].as_ref().map(|s| s.id), Some(403), "an enchanted book");
}

#[test]
fn the_lapis_slot_is_slot_37_and_takes_lapis_only() {
    let mut r = rig(Some(true), EnchConfig::default());
    assert_eq!(r.menu.slots(), 38);
    assert!(r.menu.lapis_slot());
    // placing: lapis from the cursor goes in, anything else stays on the cursor
    r.inv.cursor = Some(ItemStack::new(3, 10, 0));
    r.run(false, |m| m.click(37, 0, 0));
    assert!(r.menu.lapis.is_none(), "dirt is refused");
    assert_eq!(r.inv.cursor.as_ref().map(|s| s.id), Some(3));
    r.inv.cursor = Some(ItemStack::new(351, 40, 3));
    r.run(false, |m| m.click(37, 0, 0));
    assert!(r.menu.lapis.is_none(), "cocoa beans are refused");
    r.inv.cursor = lapis(40);
    r.run(false, |m| m.click(37, 0, 0));
    assert_eq!(st(&r.menu.lapis), lp(40));
    assert!(r.inv.cursor.is_none());
    // a vanilla client's menu has no slot 37
    let v = rig(Some(false), EnchConfig::default());
    assert_eq!(v.menu.slots(), 37);
}

#[test]
fn shift_click_moves_lapis_into_slot_37_and_back() {
    let mut r = rig(Some(true), EnchConfig::default());
    // the inventory's first main slot is menu slot 1, a hotbar slot 28..37
    r.inv.items[9] = lapis(30);
    r.inv.items[0] = lapis(50);
    r.inv.items[10] = Some(ItemStack::new(3, 5, 0));
    r.run(false, |m| m.click(1, 0, 1));
    assert_eq!(st(&r.menu.lapis), lp(30), "lapis from the inventory goes to the lapis slot");
    assert!(r.inv.items[9].is_none());
    assert!(r.menu.grid[0].is_none(), "and not into the item slot");
    r.run(false, |m| m.click(28, 0, 1));
    assert_eq!(st(&r.menu.lapis), lp(64), "stacks merge up to 64");
    assert_eq!(st(&r.inv.items[0]), lp(16), "the rest stays");
    // another item still goes to the table's item slot
    r.run(false, |m| m.click(2, 0, 1));
    assert_eq!(r.menu.grid[0].as_ref().map(|s| (s.id, s.size)), Some((3, 1)));
    // shift-click from the lapis slot returns it to the inventory (last slots first, as the item slot does)
    r.inv.items[0] = None;
    r.run(false, |m| m.click(37, 0, 1));
    assert!(r.menu.lapis.is_none());
    assert_eq!(st(&r.inv.items[8]), lp(64), "the last empty slot, the end of the hotbar (menu slot 36), is tried first");
}

#[test]
fn closing_the_window_drops_the_item_then_the_lapis() {
    let mut r = rig(Some(true), EnchConfig::default());
    r.put_item(DIAMOND_PICKAXE);
    r.menu.lapis = lapis(12);
    let ((), events) = r.run(false, |m| m.close());
    let dropped: Vec<i32> = events.iter().filter_map(|e| if let MenuEvent::Drop(s) = e { Some(s.id) } else { None }).collect();
    assert_eq!(dropped, vec![DIAMOND_PICKAXE, 351]);
    assert!(r.menu.lapis.is_none() && r.menu.grid[0].is_none());
}

#[test]
fn off_is_the_vanilla_menu() {
    let mut r = rig(None, EnchConfig::default());
    assert_eq!((r.menu.slots(), r.menu.lapis_slot()), (37, false));
    r.put_item(DIAMOND_PICKAXE);
    let offers = r.menu.enchant.costs;
    assert_eq!(r.menu.window_costs(), offers, "the property is the offer level");
    // vanilla: level 30 needs 30 levels and consumes 30 (the 1.6.4 rule), no lapis anywhere
    let (ok, events) = r.click(false, 29, 2);
    assert!(!ok && events.is_empty());
    let (ok, events) = r.click(false, 30, 2);
    assert!(ok);
    assert_eq!(levels_taken(&events), vec![-30]);
    assert!(notices(&events).is_empty());
}
