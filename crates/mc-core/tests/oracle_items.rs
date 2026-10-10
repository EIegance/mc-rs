//! Differential test: items, enchantments and dungeon loot (items.golden, ItemProbe): the generated registries, and
//! 400 chests filled with `LootEntry.addLoot` + an enchanted book exactly as `DungeonFeature` does, NBT byte for
//! byte, plus the Random's state afterwards.

use mc_core::block_entity::{BlockEntity, ChestBlockEntity};
use mc_core::item::{self, add_loot, dungeon_loot, enchanted_book_loot};
use mc_core::item_table::{DUNGEON_LOOT, ENCHANTMENTS_ALL, ITEMS};
use mc_core::nbt;
use mc_golden::load;
use mc_jvm::{JString, JavaRandom};

#[test]
fn items_match_oracle() {
    let records = load("items.golden");
    let (mut items, mut enchants, mut loot, mut chests) = (0, 0, 0, 0);
    let mut books = std::collections::BTreeSet::new();
    for r in &records {
        match r.op.as_str() {
            "item" => {
                let p = item::by_id(r.v(0).i()).unwrap_or_else(|| panic!("line {}: item missing", r.line));
                assert_eq!((p.max_stack_size, p.max_damage, p.has_custom_data), (r.v(1).i(), r.v(2).i(), r.v(3).z()), "line {}", r.line);
                items += 1;
            }
            "enchant" => {
                let e = &ENCHANTMENTS_ALL[r.v(0).i() as usize];
                assert_eq!((e.id, e.min_level, e.max_level, e.weight), (r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i()));
                enchants += 1;
            }
            "dungeonloot" => {
                let e = &DUNGEON_LOOT[r.v(0).i() as usize];
                assert_eq!((e.item, e.damage, e.min, e.max, e.weight), (r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i()));
                loot += 1;
            }
            "chest" => {
                let seed = r.v(0).l();
                let mut rnd = JavaRandom::new(seed);
                let mut entries = dungeon_loot();
                let book = enchanted_book_loot(&mut rnd);
                books.insert(format!("{:?}", book.item.nbt));
                entries.push(book);
                let mut chest = ChestBlockEntity::default();
                add_loot(&mut rnd, &entries, ChestBlockEntity::SIZE, 8, |slot, s| chest.set_item(slot, s));
                let nbt = BlockEntity::Chest(chest).write_nbt(0, 0, 0);
                let bytes = nbt::write_ref(&JString::from(""), &nbt).unwrap();
                assert_eq!(bytes, r.bytes(1), "line {}: chest for seed {seed}", r.line);
                assert_eq!(rnd.next_long(), r.v(2).l(), "line {}: Random state", r.line);
                chests += 1;
            }
            other => panic!("unknown op {other}"),
        }
    }
    assert_eq!((items, enchants, loot, chests), (ITEMS.len(), ENCHANTMENTS_ALL.len(), DUNGEON_LOOT.len(), 400));
    assert!(books.len() > 30, "coverage: {} distinct enchanted books", books.len());
    eprintln!("items: {items} items, {enchants} enchantments, {loot} loot entries, {chests} chests identical ({} distinct books)", books.len());
}
