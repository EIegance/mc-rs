//! ST-6: the vanilla loot tables (`mc_core::loot::vanilla`) roll exactly like 1.6.4's `WeightedRandomChestContent` generation: the same
//! stacks in the same slots, and the Random in the same state afterwards, for every chest kind, over hundreds of seeds. The reference here is
//! the original sequence written out with `item::add_loot` and the constants the structure generators use; the end-to-end proof against the
//! original game is the oracle tests run with the tables forced (`oracle_loot_tables`, and `MC_LOOT_FORCE_TABLES=1`).

use std::sync::Arc;

use mc_content::loot::{LootTable, VANILLA};
use mc_core::feature::BONUS_LOOT_ROWS;
use mc_core::item::{self, add_loot, dungeon_loot, enchanted_book_loot, enchanted_book_loot_with, ItemStack, LootEntry};
use mc_core::loot::{vanilla, Context, LootHandle};
use mc_core::structure::{fortress, mineshaft, stronghold, temple, village};
use mc_jvm::JavaRandom;

type Row = (i32, i32, i32, i32, i32);

fn entries(rows: &[Row]) -> Vec<LootEntry> {
    rows.iter().map(|&(item, damage, min, max, weight)| LootEntry { item: ItemStack::new(item, 1, damage), min, max, weight }).collect()
}

fn with_book(rows: &[Row], book: LootEntry) -> Vec<LootEntry> {
    let mut v = entries(rows);
    v.push(book);
    v
}

/// 1.6.4's order at each site: the entries (the book's draws among them), the amount, then `addLoot`. Returns the slots and the size.
fn legacy(id: &str, r: &JavaRandom) -> (i32, Vec<(i32, ItemStack)>) {
    let (list, amount, size) = match id {
        vanilla::DUNGEON => {
            let mut e = dungeon_loot();
            e.push(enchanted_book_loot(r));
            (e, 8, 27)
        }
        vanilla::DESERT_TEMPLE | vanilla::JUNGLE_TEMPLE => {
            let e = with_book(&temple::TREASURE_LOOT, enchanted_book_loot(r));
            (e, 2 + r.next_int_bounded(5), 27)
        }
        vanilla::JUNGLE_DISPENSER => (entries(&temple::TRAP_LOOT), 2, 9),
        vanilla::STRONGHOLD_CORRIDOR => {
            let e = with_book(&stronghold::CHEST_CORRIDOR_LOOT, enchanted_book_loot(r));
            (e, 2 + r.next_int_bounded(2), 27)
        }
        vanilla::STRONGHOLD_CROSSING => {
            let e = with_book(&stronghold::ROOM_CROSSING_LOOT, enchanted_book_loot(r));
            (e, 1 + r.next_int_bounded(4), 27)
        }
        vanilla::STRONGHOLD_LIBRARY => {
            let e = with_book(&stronghold::LIBRARY_LOOT, enchanted_book_loot_with(r, 1, 5, 2));
            (e, 1 + r.next_int_bounded(4), 27)
        }
        vanilla::MINESHAFT => {
            let e = with_book(&mineshaft::LOOT, enchanted_book_loot(r));
            (e, 3 + r.next_int_bounded(4), 27)
        }
        vanilla::BLACKSMITH => (entries(&village::BLACKSMITH_LOOT), 3 + r.next_int_bounded(6), 27),
        vanilla::BONUS_CHEST => (entries(&BONUS_LOOT_ROWS), 10, 27),
        vanilla::NETHER_FORTRESS => (entries(&fortress::LOOT_ROWS), 2 + r.next_int_bounded(4), 27),
        other => panic!("no legacy sequence for {other}"),
    };
    let mut out = Vec::new();
    add_loot(r, &list, size, amount, |slot, s| out.push((slot, s)));
    (size, out)
}

fn via_table(t: Arc<LootTable>, r: &JavaRandom, size: i32) -> Vec<(i32, ItemStack)> {
    let h = LootHandle::new(t, None);
    let ctx = Context::default();
    let prep = h.prepare(r, &ctx);
    let mut out = Vec::new();
    h.fill(prep, r, &ctx, size, &mut |slot, s| out.push((slot, s)));
    out
}

fn seed(n: i64) -> i64 {
    n.wrapping_mul(0x2545_F491_4F6C_DD1D).wrapping_add(0x9E37_79B9)
}

const CHESTS: [&str; 11] = [
    vanilla::DUNGEON,
    vanilla::DESERT_TEMPLE,
    vanilla::JUNGLE_TEMPLE,
    vanilla::JUNGLE_DISPENSER,
    vanilla::STRONGHOLD_CORRIDOR,
    vanilla::STRONGHOLD_CROSSING,
    vanilla::STRONGHOLD_LIBRARY,
    vanilla::MINESHAFT,
    vanilla::BLACKSMITH,
    vanilla::BONUS_CHEST,
    vanilla::NETHER_FORTRESS,
];

#[test]
fn every_chest_table_rolls_like_the_1_6_4_code() {
    let mut stacks = 0;
    let mut books = 0;
    for id in CHESTS {
        let table = vanilla::default(id).unwrap_or_else(|| panic!("no table {id}"));
        for n in 0..500 {
            let (a, b) = (JavaRandom::new(seed(n)), JavaRandom::new(seed(n)));
            let (size, want) = legacy(id, &a);
            let got = via_table(table.clone(), &b, size);
            assert_eq!(format!("{want:?}"), format!("{got:?}"), "{id} seed {n}: the stacks");
            assert_eq!(a.state(), b.state(), "{id} seed {n}: the Random afterwards");
            stacks += got.len();
            books += got.iter().filter(|(_, s)| s.id == item::ENCHANTED_BOOK).count();
        }
    }
    // (the run is not vacuous: stacks of every kind came out, enchanted books among them)
    assert!(stacks > 20_000, "{stacks} stacks");
    assert!(books > 100, "{books} enchanted books");
}

#[test]
fn a_table_through_its_json_rolls_the_same() {
    for id in CHESTS {
        let t = vanilla::default(id).unwrap();
        let again = Arc::new(LootTable::parse(t.to_json().as_bytes()).unwrap());
        for n in 0..40 {
            let (a, b) = (JavaRandom::new(seed(n)), JavaRandom::new(seed(n)));
            let size = if id == vanilla::JUNGLE_DISPENSER { 9 } else { 27 };
            assert_eq!(format!("{:?}", via_table(t.clone(), &a, size)), format!("{:?}", via_table(again.clone(), &b, size)), "{id}");
            assert_eq!(a.state(), b.state());
        }
    }
}

/// A chest that is not placed still uses the draws 1.6.4 makes for the arguments (the book, the amount): `prepare` consumes them, `fill` the rest.
#[test]
fn prepare_draws_what_the_arguments_draw() {
    let id = vanilla::STRONGHOLD_CORRIDOR;
    let (a, b) = (JavaRandom::new(77), JavaRandom::new(77));
    let book = enchanted_book_loot(&a);
    let _ = (book, 2 + a.next_int_bounded(2));
    let h = LootHandle::new(vanilla::default(id).unwrap(), None);
    let _prepared = h.prepare(&b, &Context::default());
    assert_eq!(a.state(), b.state());
}

#[test]
fn the_vanilla_ids_all_have_tables() {
    for (id, _, _) in VANILLA {
        assert!(vanilla::default(id).is_some(), "{id}");
    }
}
