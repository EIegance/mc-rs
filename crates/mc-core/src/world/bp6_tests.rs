//! The backports of BP-6 on a world: the modern sponge (`bp_sponge`) and modern fishing with its enchantments (`bp_fishing`, `bp_fishing_enchants`). With the
//! set empty (a world's default) every one of them is 1.6.4's.

use super::*;
use crate::block_entity::FurnaceBlockEntity;
use crate::bp_ext::{fishing as fx, sponge};
use crate::chunk::Chunk;
use crate::entity::{BobberEntity, Entity};
use crate::item::ItemStack;
use mc_backports::{Backports, Feature};
use mc_jvm::JavaRandom;

const STONE: u8 = 1;
const WATER: u8 = 9;

/// A world of 5 x 5 chunks: stone up to y = 59, then `water_from..=water_to` of still water, air above; the backports `b`; sounds and events kept.
fn sea(b: Backports, water_from: usize, water_to: usize) -> World {
    let mut w = World::new(false);
    let mut blocks = vec![0u8; 16 * 16 * 256];
    for bx in 0..16 {
        for bz in 0..16 {
            for y in 0..60 {
                blocks[bx << 11 | bz << 7 | y] = STONE;
            }
            for y in water_from..=water_to {
                blocks[bx << 11 | bz << 7 | y] = WATER;
            }
        }
    }
    for cx in -2..=2 {
        for cz in -2..=2 {
            w.insert_chunk(Chunk::from_blocks(&blocks, cx, cz, true));
        }
    }
    w.backports = b;
    w.log_sounds = true;
    w
}

fn count_water(w: &mut World, r: i32) -> usize {
    let mut n = 0;
    for x in -r..=r {
        for y in 60..64 {
            for z in -r..=r {
                if matches!(w.get_block(x, y, z), 8 | 9) {
                    n += 1;
                }
            }
        }
    }
    n
}

#[test]
fn a_sponge_in_a_big_pool_takes_64_cells_within_6_steps_and_turns_wet() {
    let mut w = sea(Backports::none().with(Feature::Sponge, true), 60, 63);
    let before = count_water(&mut w, 20);
    assert!(w.set_block_with_metadata(0, 62, 0, 19, 0, 3));
    let after = count_water(&mut w, 20);
    // (the sponge replaced one water cell of its own: 64 more went with the search)
    assert_eq!(before - after, 1 + 64, "64 water cells went");
    assert_eq!((w.get_block(0, 62, 0), w.get_block_metadata(0, 62, 0)), (19, 1), "the sponge is wet now");
    // every cell that went lies within 6 steps of the sponge; the cell 7 steps away is still water
    for x in -8..=8i32 {
        for y in 60..64i32 {
            for z in -8..=8i32 {
                let d = x.abs() + (y - 62i32).abs() + z.abs();
                if d > 6 {
                    assert!(matches!(w.get_block(x, y, z), 8 | 9), "({x},{y},{z}) is {d} steps away and stays");
                }
            }
        }
    }
    // the sound of the absorbing was made (once), at the sponge
    let heard: Vec<_> = w.heard.iter().filter_map(|e| if let EntityEvent::Sound { name, x, y, z, .. } = e { Some((*name, *x, *y, *z)) } else { None }).collect();
    assert_eq!(heard, [("bp.sponge.absorb", 0.5, 62.5, 0.5)]);
    // a wet sponge is not soaking more: a neighbour changing does nothing
    w.neighbor_changed(0, 62, 0, 0);
    assert_eq!(count_water(&mut w, 20), after);
}

#[test]
fn a_small_pool_is_taken_whole_and_a_sponge_with_no_water_stays_dry() {
    // 3 cells of water in a dry world
    let mut w = sea(Backports::none().with(Feature::Sponge, true), 61, 60);
    for x in 1..=3 {
        w.set_block_with_metadata(x, 61, 0, 9, 0, 0);
    }
    assert!(w.set_block_with_metadata(0, 61, 0, 19, 0, 3));
    assert_eq!(count_water(&mut w, 8), 0);
    assert_eq!(w.get_block_metadata(0, 61, 0), 1);
    // nothing to soak: it stays dry, silently
    let mut w = sea(Backports::none().with(Feature::Sponge, true), 61, 60);
    w.set_block_with_metadata(0, 61, 0, 19, 0, 3);
    assert_eq!(w.get_block_metadata(0, 61, 0), 0);
    assert!(w.heard.is_empty());
}

#[test]
fn water_flowing_up_to_a_sponge_is_soaked_up() {
    let mut w = sea(Backports::none().with(Feature::Sponge, true), 61, 60);
    w.set_block_with_metadata(0, 61, 0, 19, 0, 3);
    assert_eq!(w.get_block_metadata(0, 61, 0), 0, "dry in a dry world");
    // a water source placed against it tells it (neighbourChanged)
    w.set_block_with_metadata(1, 61, 0, 9, 0, 3);
    assert_eq!(w.get_block_metadata(0, 61, 0), 1);
    assert_eq!(w.get_block(1, 61, 0), 0, "the source went");
}

#[test]
fn with_the_switch_off_a_sponge_does_nothing() {
    let mut w = sea(Backports::none(), 60, 63);
    let before = count_water(&mut w, 20);
    w.set_block_with_metadata(0, 62, 0, 19, 0, 3);
    assert_eq!(count_water(&mut w, 20), before - 1, "only the cell the sponge replaced");
    assert_eq!(w.get_block_metadata(0, 62, 0), 0);
    // ... and another switch alone does not turn it on
    let mut w = sea(Backports::none().with(Feature::Fishing, true), 60, 63);
    w.set_block_with_metadata(0, 62, 0, 19, 0, 3);
    assert_eq!(w.get_block_metadata(0, 62, 0), 0);
}

#[test]
fn a_sponge_at_the_edge_of_the_loaded_world_does_not_load_chunks_or_crash() {
    let mut w = World::new(false);
    w.insert_chunk(Chunk::empty(0, 0));
    w.backports = Backports::none().with(Feature::Sponge, true);
    w.set_block_with_metadata(1, 64, 1, 9, 0, 0);
    w.set_block_with_metadata(2, 64, 1, 19, 0, 3);
    assert_eq!(w.get_block_metadata(2, 64, 1), 0, "the 13 x 13 x 13 box is not all loaded: nothing happens");
    assert!(matches!(w.get_block(1, 64, 1), 8 | 9));
}

#[test]
fn a_wet_sponge_dries_at_once_in_the_nether() {
    let mut w = sea(Backports::none().with(Feature::Sponge, true), 61, 60);
    w.dimension = -1;
    assert!(w.set_block_with_metadata(0, 61, 0, 19, 1, 3));
    assert_eq!((w.get_block(0, 61, 0), w.get_block_metadata(0, 61, 0)), (19, 0), "dry again");
    assert!(w.heard.iter().any(|e| matches!(e, EntityEvent::WorldEvent { event: 2009, x: 0, y: 61, z: 0, .. })), "the smoke");
    assert!(w.heard.iter().any(|e| matches!(e, EntityEvent::Sound { name: "random.fizz", .. })), "the hiss");
    // in the overworld it stays wet
    let mut w = sea(Backports::none().with(Feature::Sponge, true), 61, 60);
    assert!(w.set_block_with_metadata(0, 61, 0, 19, 1, 3));
    assert_eq!(w.get_block_metadata(0, 61, 0), 1);
    // and a placed wet sponge item is a wet sponge, a dropped wet sponge is a wet sponge item
    w.drop_items(0, 61, 0, 19, 1);
    let dropped: Vec<_> = w.entity_map.values().filter_map(|e| if let Entity::Item(i) = e { Some((i.stack.id, i.stack.metadata)) } else { None }).collect();
    assert_eq!(dropped, [(19, 1)]);
}

#[test]
fn the_furnace_dries_a_wet_sponge_and_an_empty_bucket_in_the_fuel_slot_fills() {
    let wet = ItemStack::new(19, 1, 1);
    let dry = ItemStack::new(19, 1, 0);
    // off: no recipe
    assert!(World::smelting_result_for(&wet).is_none());
    sponge::scoped(true, || {
        let r = World::smelting_result_for(&wet).expect("a wet sponge smelts");
        assert_eq!((r.id, r.metadata, r.size), (19, 0, 1));
        assert!(World::smelting_result_for(&dry).is_none(), "a dry sponge does not");
        assert!(World::smelting_result_for(&ItemStack::new(4, 1, 0)).is_some(), "1.6.4's recipes stay");
        assert_eq!(World::smelting_xp(19), sponge::SMELT_XP);
        // a furnace with a wet sponge, a bucket and a lit fire
        let mut f = FurnaceBlockEntity::default();
        f.inventory[0] = Some(ItemStack::new(19, 2, 1));
        f.inventory[1] = Some(ItemStack::new(325, 1, 0));
        assert!(World::furnace_can_cook(&f));
        World::furnace_finish_cooking(&mut f);
        assert_eq!(f.inventory[0].as_ref().map(|s| (s.id, s.metadata, s.size)), Some((19, 1, 1)));
        assert_eq!(f.inventory[2].as_ref().map(|s| (s.id, s.metadata, s.size)), Some((19, 0, 1)));
        assert_eq!(f.inventory[1].as_ref().map(|s| s.id), Some(326), "the empty bucket is a water bucket now");
        // another stack in the fuel slot stays as it is
        let mut f = FurnaceBlockEntity::default();
        f.inventory[0] = Some(ItemStack::new(19, 1, 1));
        f.inventory[1] = Some(ItemStack::new(263, 3, 0));
        World::furnace_finish_cooking(&mut f);
        assert_eq!(f.inventory[1].as_ref().map(|s| (s.id, s.size)), Some((263, 3)));
        // a wet sponge does not stack onto a smelted dry one's slot when the output is something else
        let mut f = FurnaceBlockEntity::default();
        f.inventory[0] = Some(ItemStack::new(19, 1, 1));
        f.inventory[2] = Some(ItemStack::new(1, 1, 0));
        assert!(!World::furnace_can_cook(&f));
    });
}

#[test]
fn the_sponge_item_has_subtypes_only_while_the_backport_is_on() {
    assert!(!crate::item::by_id(19).unwrap().has_custom_data);
    sponge::scoped(true, || assert!(crate::item::by_id(19).unwrap().has_custom_data));
    assert!(!crate::item::by_id(19).unwrap().has_custom_data);
}

// -------------------------------------------------------------------------------------------------------------------------- fishing

/// Tosses `n` rolls of the table `w.fishing_loot()` and counts (fish, junk, treasure). Fish is the raw fish; treasure is a name tag, a saddle, a bow, an
/// enchanted book or an enchanted fishing rod; the rest is junk.
fn catches(w: &World, luck: i32, open_water: bool, n: usize, seed: i64) -> (usize, usize, usize) {
    let h = w.fishing_loot().expect("a table");
    let r = JavaRandom::new(seed);
    let ctx = crate::loot::Context { by_player: true, luck: luck as f32, open_water, ..Default::default() };
    let (mut fish, mut junk, mut treasure) = (0, 0, 0);
    for _ in 0..n {
        let drops = h.drops(&r, &ctx);
        assert_eq!(drops.len(), 1, "one stack per catch");
        let s = &drops[0];
        let enchanted = s.nbt.as_ref().is_some_and(|t| t.contains("ench") || t.contains("StoredEnchantments"));
        match s.id {
            349 => fish += 1,
            421 | 329 | 261 | 403 => treasure += 1,
            346 if enchanted => treasure += 1,
            _ => junk += 1,
        }
    }
    (fish, junk, treasure)
}

fn near(count: usize, n: usize, p: f64) {
    let got = count as f64 / n as f64;
    assert!((got - p).abs() < 0.015, "{count} of {n} = {got}, wanted {p}");
}

#[test]
fn the_catch_categories_are_85_10_5_and_luck_of_the_sea_moves_them_toward_treasure() {
    fx::scoped_enchants(true, || {
        let w = sea(Backports::all(), 60, 63);
        let n = 30_000;
        // open water, no luck: fish 85, junk 10, treasure 5
        let (fish, junk, treasure) = catches(&w, 0, true, n, 11);
        near(fish, n, 0.85);
        near(junk, n, 0.10);
        near(treasure, n, 0.05);
        // Luck of the Sea III: weights 82, 4 and 11 (quality -1, -2, +2 times the level)
        let (fish, junk, treasure) = catches(&w, 3, true, n, 12);
        near(fish, n, 82.0 / 97.0);
        near(junk, n, 4.0 / 97.0);
        near(treasure, n, 11.0 / 97.0);
        // Luck of the Sea I: 84, 8, 7
        let (fish, junk, treasure) = catches(&w, 1, true, n, 13);
        near(fish, n, 84.0 / 99.0);
        near(junk, n, 8.0 / 99.0);
        near(treasure, n, 7.0 / 99.0);
    });
}

#[test]
fn treasure_needs_open_water() {
    fx::scoped_enchants(true, || {
        let w = sea(Backports::all(), 60, 63);
        let n = 20_000;
        for luck in [0, 3] {
            let (fish, junk, treasure) = catches(&w, luck, false, n, 21 + luck as i64);
            assert_eq!(treasure, 0, "luck {luck}: no treasure outside open water");
            assert_eq!(fish + junk, n);
        }
        // without luck: fish 85 of 95, junk 10 of 95
        let (fish, junk, _) = catches(&w, 0, false, n, 25);
        near(fish, n, 85.0 / 95.0);
        near(junk, n, 10.0 / 95.0);
        // with luck: fish 82 of 86
        let (fish, _, _) = catches(&w, 3, false, n, 26);
        near(fish, n, 82.0 / 86.0);
        let (_, _, treasure) = catches(&w, 0, true, n, 27);
        assert!(treasure > 0);
    });
}

#[test]
fn the_junk_and_the_treasure_are_items_of_1_6_4_and_the_fish_is_the_raw_fish() {
    fx::scoped_enchants(true, || {
        let w = sea(Backports::all(), 60, 63);
        let h = w.fishing_loot().unwrap();
        let r = JavaRandom::new(5);
        let ctx = crate::loot::Context { by_player: true, luck: 3.0, open_water: true, ..Default::default() };
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..40_000 {
            for s in h.drops(&r, &ctx) {
                assert!(crate::item::by_id(s.id).is_some(), "item {} exists in 1.6.4", s.id);
                seen.insert(s.id);
            }
        }
        // the whole junk list, the whole treasure list and the fish
        for id in [349, 111, 301, 334, 352, 373, 287, 346, 281, 280, 351, 131, 367, 421, 329, 261, 403] {
            assert!(seen.contains(&id), "item {id} was never caught");
        }
        assert_eq!(seen.len(), 17);
    });
}

#[test]
fn the_treasure_is_worn_and_enchanted_and_the_junk_boots_and_rods_are_damaged() {
    fx::scoped_enchants(true, || {
        let w = sea(Backports::all(), 60, 63);
        let h = w.fishing_loot().unwrap();
        let r = JavaRandom::new(77);
        let ctx = crate::loot::Context { by_player: true, luck: 3.0, open_water: true, ..Default::default() };
        let (mut bow, mut rod, mut book, mut boots) = (0, 0, 0, 0);
        for _ in 0..30_000 {
            for s in h.drops(&r, &ctx) {
                let enchanted = s.nbt.as_ref().is_some_and(|t| t.contains("ench"));
                match s.id {
                    261 => {
                        bow += 1;
                        assert!(enchanted && s.metadata >= 384 * 3 / 4 - 1, "a bow with at most a quarter left, enchanted: {}", s.metadata);
                    }
                    346 if enchanted => {
                        rod += 1;
                        let levels = crate::anvil::get_enchantments(&s);
                        assert!(levels.iter().all(|e| e.0 == 61 || e.0 == 62), "only Luck of the Sea and Lure fit a rod: {levels:?}");
                        assert!(s.metadata >= 48);
                    }
                    403 => {
                        book += 1;
                        assert!(s.nbt.as_ref().is_some_and(|t| t.contains("StoredEnchantments")));
                    }
                    301 => boots += 1,
                    _ => {}
                }
            }
        }
        assert!(bow > 0 && rod > 0 && book > 0 && boots > 0, "{bow} {rod} {book} {boots}");
    });
}

#[test]
fn the_default_is_1_6_4s_one_raw_fish_and_a_pack_table_still_wins() {
    let w = sea(Backports::none(), 60, 63);
    assert!(w.fishing_loot().is_none(), "no table: the raw fish of 1.6.4");
    // the 1.6.4 table itself is the raw fish
    let t = crate::loot::vanilla::default(crate::loot::vanilla::FISHING).unwrap();
    let h = crate::loot::LootHandle::new(t, None);
    let r = JavaRandom::new(1);
    for _ in 0..50 {
        let d = h.drops(&r, &crate::loot::Context::default());
        assert_eq!(d.len(), 1);
        assert_eq!((d[0].id, d[0].size), (349, 1));
    }
    // another switch does not turn modern fishing on
    assert!(sea(Backports::none().with(Feature::Sponge, true), 60, 63).fishing_loot().is_none());
}

#[test]
fn a_fishing_rod_takes_luck_of_the_sea_and_lure_at_a_table_and_a_book_offers_them() {
    // off: 1.6.4's rod is not enchantable and the list is the 22
    fx::scoped_enchants(false, || {
        assert!(crate::enchant::available_entries(30, 346).is_none());
        assert!(crate::enchant::enchantment_entries(&JavaRandom::new(1), 346, 30).is_none());
        assert_eq!(crate::item::enchantments_all().len(), 22);
        let book = crate::enchant::available_entries(30, 340).unwrap();
        assert!(book.iter().all(|e| e.id != 61 && e.id != 62));
    });
    fx::scoped_enchants(true, || {
        let rod = ItemStack::new(346, 1, 0);
        assert!(crate::enchant::is_enchantable(&rod));
        // at 20 levels both are on offer (level 1 and 2: costs 15..61 and 24..71)
        let ids: Vec<_> = crate::enchant::available_entries(30, 346).unwrap().into_iter().map(|e| (e.id, e.level)).collect();
        assert!(ids.contains(&(61, 2)) && ids.contains(&(62, 2)), "{ids:?}");
        assert!(ids.iter().all(|e| e.0 == 61 || e.0 == 62), "nothing else fits a rod: {ids:?}");
        // the table rolls them: over many rolls a rod gets each
        let r = JavaRandom::new(3);
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..200 {
            let mut s = ItemStack::new(346, 1, 0);
            crate::enchant::add_random_enchantment(&r, &mut s, 30);
            for (id, _) in crate::anvil::get_enchantments(&s) {
                seen.insert(id);
            }
        }
        assert_eq!(seen.into_iter().collect::<Vec<_>>(), [61, 62]);
        // a book offers them besides the others
        let book = crate::enchant::available_entries(30, 340).unwrap();
        assert!(book.iter().any(|e| e.id == 61) && book.iter().any(|e| e.id == 62));
        // they are not for a pickaxe
        assert!(crate::enchant::available_entries(30, 257).unwrap().iter().all(|e| e.id != 61 && e.id != 62));
        // a book of Luck of the Sea comes up in dungeon loot too
        assert_eq!(crate::item::enchantments_all().len(), 24);
        // the anvil may combine them on a rod
        assert!(crate::anvil::can_enchant(61, &rod) && crate::anvil::can_enchant(62, &rod));
        assert!(!crate::anvil::can_enchant(61, &ItemStack::new(257, 1, 0)));
        // the costs: 15 / 24 / 33 up to 61 / 71 / 81
        assert_eq!((crate::enchant::min_xp(61, 1), crate::enchant::max_xp(61, 1)), (15, 61));
        assert_eq!((crate::enchant::min_xp(62, 3), crate::enchant::max_xp(62, 3)), (33, 81));
        assert_eq!((crate::enchant::max_level(61), crate::enchant::weight(62)), (3, 2));
    });
}

/// A server world with a pool, a player who holds a rod (with Lure and Luck of the Sea) and a bobber just over the water.
fn pool_with_bobber(b: Backports, rod: ItemStack) -> (World, BobberEntity, u64) {
    let mut w = sea(b, 60, 63);
    let mut p = w.new_server_player("a", (0, 64, 0), 0, 2);
    let slot = p.selected_slot as usize;
    p.inventory.items[slot] = Some(rod);
    p.base.set_position(0.5, 64.0, 0.5);
    let mut bob = if w.modern_fishing() { w.new_modern_bobber_by(&p) } else { w.new_bobber_by(&p) };
    bob.base.set_position(0.5, 66.5, 6.5);
    bob.base.velocity_x = 0.0;
    bob.base.velocity_y = -0.1;
    bob.base.velocity_z = 0.0;
    let (id, pid) = (bob.base.id, p.base.id);
    p.fish_hook = Some(id);
    w.entity_map.insert(pid, Entity::Player(Box::new(p)));
    (w, bob, pid)
}

fn enchanted_rod(luck: i32, lure: i32) -> ItemStack {
    let mut rod = ItemStack::new(346, 1, 0);
    if luck > 0 {
        crate::enchant::add_enchantment(&mut rod, 61, luck);
    }
    if lure > 0 {
        crate::enchant::add_enchantment(&mut rod, 62, lure);
    }
    rod
}

#[test]
fn a_cast_reads_the_rods_enchantments_and_leaves_in_the_look_direction() {
    let mut w = sea(Backports::all(), 60, 63);
    let mut p = w.new_server_player("a", (0, 64, 0), 0, 2);
    let slot = p.selected_slot as usize;
    p.inventory.items[slot] = Some(enchanted_rod(2, 3));
    p.base.yaw = 0.0;
    p.living.pitch = 0.0;
    let b = w.new_modern_bobber_by(&p);
    let m = b.modern.as_ref().unwrap();
    assert_eq!((m.luck, m.lure, m.state), (2, 3, fx::HookState::Flying));
    assert!(b.base.velocity_z > 0.9 && b.base.velocity_x.abs() < 0.1, "south at yaw 0: {} {}", b.base.velocity_x, b.base.velocity_z);
    assert!((b.base.y - (p.base.y + 1.62 - p.base.eye_height as f64)).abs() < 1e-9, "from the eye");
    // with the enchantment switch off the levels count for nothing
    let w = sea(Backports::none().with(Feature::Fishing, true), 60, 63);
    let b = w.new_modern_bobber_by(&p);
    let m = b.modern.as_ref().unwrap();
    assert_eq!((m.luck, m.lure), (0, 0));
}

#[test]
fn a_bobber_floats_on_the_surface_bobs_and_waits_for_a_fish() {
    let (mut w, mut b, pid) = pool_with_bobber(Backports::all(), enchanted_rod(0, 0));
    let surface = 63.0 + 8.0 / 9.0;
    let mut bobbed = false;
    let mut wakes = 0;
    let mut bitten_at = None;
    for tick in 0..4000 {
        w.time += 1;
        w.bobber_tick(&mut b);
        assert!(!b.base.removed, "tick {tick}");
        let m = b.modern.as_ref().unwrap();
        if m.state == fx::HookState::Bobbing {
            bobbed = true;
            if tick > 100 && bitten_at.is_none() {
                assert!((b.base.y - surface).abs() < 0.5, "tick {tick}: it floats at the surface, y = {}", b.base.y);
            }
        }
        wakes += w.heard.drain(..).filter(|e| matches!(e, EntityEvent::Particle { name: "wake", count: 0, .. })).count();
        if m.biting && bitten_at.is_none() {
            bitten_at = Some(tick);
            assert!(m.nibble >= 20 && m.nibble <= 40, "the window: {}", m.nibble);
            break;
        }
    }
    assert!(bobbed, "it settled in the water");
    let at = bitten_at.expect("a fish bites within 4000 ticks");
    assert!(at >= 100, "the wait is at least 100 ticks: {at}");
    assert!(wakes >= 2, "the fish left a trail of water drops on the way: {wakes}");
    // reeling in during the window lands a catch (one stack of the table) with experience
    let Some(Entity::Player(mut p)) = w.entity_map.remove(&pid) else { panic!("the player") };
    let items_before = w.entity_map.values().filter(|e| matches!(e, Entity::Item(_))).count();
    let wear = w.bobber_retrieve(&mut b, &mut p);
    assert_eq!(wear, 1);
    assert!(b.base.removed && p.fish_hook.is_none());
    assert_eq!(w.entity_map.values().filter(|e| matches!(e, Entity::Item(_))).count(), items_before + 1);
    assert!(w.entity_map.values().any(|e| matches!(e, Entity::XpOrb(_))), "experience");
}

#[test]
fn the_fish_leaves_a_long_clear_wake_and_the_bobber_dips_at_the_bite() {
    let (mut w, mut b, _pid) = pool_with_bobber(Backports::all(), enchanted_rod(0, 0));
    let mut per_tick: Vec<usize> = Vec::new();
    let mut farthest = 0.0f64;
    let mut dipped = false;
    let mut approaching = false;
    for _ in 0..4000 {
        w.time += 1;
        w.bobber_tick(&mut b);
        let m = b.modern.as_ref().unwrap();
        let wakes: Vec<(f64, f64)> = w.heard.drain(..).filter_map(|e| if let EntityEvent::Particle { name: "wake", count: 0, x, z, .. } = e { Some((x, z)) } else { None }).collect();
        if m.time_until_hooked > 0 && !m.biting {
            approaching = true;
            per_tick.push(wakes.len());
            for (x, z) in &wakes {
                farthest = farthest.max(((x - b.base.x).powi(2) + (z - b.base.z).powi(2)).sqrt());
            }
        }
        if m.biting {
            // the first tick of the bite: the drawn bobber is lifted less than a tick later it is under the surface
            let mut m2 = m.clone();
            m2.bite_age = 2;
            assert!(fx::render_lift(&m2, 0.0) + 0.25 < 0.0);
            dipped = true;
            break;
        }
    }
    assert!(approaching && dipped);
    // every tick of the swim has the pair at the fish; far out, the trail between it and the bobber besides
    assert!(per_tick.len() >= 19, "the swim takes at least 20 ticks: {}", per_tick.len());
    let total: usize = per_tick.iter().sum();
    assert!(total >= 4 * 20, "a thick wake: {total} drops in {} ticks", per_tick.len());
    assert!(per_tick.iter().any(|&n| n >= 8), "a trail of drops between the fish and the bobber: {per_tick:?}");
    assert!(farthest >= 2.5, "the wake starts out at the fish, {farthest} blocks away");
}

#[test]
fn reeling_in_before_the_bite_catches_nothing() {
    let (mut w, mut b, pid) = pool_with_bobber(Backports::all(), enchanted_rod(0, 0));
    for _ in 0..30 {
        w.time += 1;
        w.bobber_tick(&mut b);
    }
    let Some(Entity::Player(mut p)) = w.entity_map.remove(&pid) else { panic!("the player") };
    assert_eq!(b.modern.as_ref().unwrap().nibble, 0);
    let wear = w.bobber_retrieve(&mut b, &mut p);
    assert_eq!(wear, 0);
    assert!(!w.entity_map.values().any(|e| matches!(e, Entity::Item(_) | Entity::XpOrb(_))));
}

/// The tick a rod with `lure` levels has a bite, over `trials` casts.
fn bite_ticks(lure: i32, trials: i64) -> Vec<i32> {
    let mut out = Vec::new();
    for trial in 0..trials {
        fx::scoped_enchants(true, || {
            let (mut w, mut b, _) = pool_with_bobber(Backports::all(), enchanted_rod(0, lure));
            w.time = 1_000_000 * (trial + 1);
            for tick in 0..3000 {
                w.time += 1;
                w.bobber_tick(&mut b);
                w.heard.clear();
                if b.modern.as_ref().is_some_and(|m| m.biting) {
                    out.push(tick);
                    return;
                }
            }
            out.push(3000);
        });
    }
    out
}

#[test]
fn lure_shortens_the_wait_for_a_bite() {
    let median = |mut v: Vec<i32>| {
        v.sort_unstable();
        v[v.len() / 2]
    };
    let none = median(bite_ticks(0, 25));
    let three = median(bite_ticks(3, 25));
    assert!(none > 250, "a plain rod waits about 100 + 350 ticks for the fish: {none}");
    assert!(three < none - 150, "Lure III takes 300 ticks off the first wait: {three} against {none}");
}

#[test]
fn a_client_predicts_the_flight_and_the_wobble_without_the_wait() {
    let (mut w, mut b, _) = pool_with_bobber(Backports::all(), enchanted_rod(0, 0));
    w.is_multiplayer = true;
    let mut out = Vec::new();
    for _ in 0..200 {
        w.time += 1;
        w.bobber_client_tick(&mut b, &[], &mut out);
    }
    let m = b.modern.as_ref().unwrap();
    assert_eq!(m.state, fx::HookState::Bobbing);
    assert!((b.base.y - (63.0 + 8.0 / 9.0)).abs() < 0.5, "{}", b.base.y);
    assert_eq!((m.nibble, m.time_until_lured, m.time_until_hooked), (0, 0, 0), "the wait is the server's");
    // the server told it the fish bites: the bobber is pulled down
    let top = b.base.y;
    b.modern.as_mut().unwrap().biting = true;
    let mut lowest = top;
    for _ in 0..30 {
        w.time += 1;
        w.bobber_client_tick(&mut b, &[], &mut out);
        lowest = lowest.min(b.base.y);
    }
    assert!(lowest < top - 0.05, "it dips: {top} -> {lowest}");
}

#[test]
fn with_the_switch_off_the_bobber_is_1_6_4s() {
    let (mut w, mut b, _) = pool_with_bobber(Backports::none(), ItemStack::new(346, 1, 0));
    assert!(b.modern.is_none());
    for _ in 0..50 {
        w.bobber_tick(&mut b);
    }
    assert!(b.modern.is_none(), "no modern state appears");
    assert!(!w.heard.iter().any(|e| matches!(e, EntityEvent::Particle { .. })));
}

#[test]
fn a_hook_that_lies_on_the_ground_goes_away_after_1200_ticks() {
    // dry land: stone up to y = 59, no water
    let mut w = sea(Backports::all(), 61, 60);
    let mut p = w.new_server_player("a", (0, 64, 0), 0, 2);
    let slot = p.selected_slot as usize;
    p.inventory.items[slot] = Some(ItemStack::new(346, 1, 0));
    let mut b = w.new_modern_bobber_by(&p);
    b.base.set_position(0.5, 60.4, 8.5);
    b.base.velocity_x = 0.0;
    b.base.velocity_y = -0.1;
    b.base.velocity_z = 0.0;
    p.fish_hook = Some(b.base.id);
    let pid = p.base.id;
    w.entity_map.insert(pid, Entity::Player(Box::new(p)));
    let mut gone_at = None;
    for tick in 0..1400 {
        w.time += 1;
        w.bobber_tick(&mut b);
        if b.base.removed {
            gone_at = Some(tick);
            break;
        }
    }
    let at = gone_at.expect("it goes away");
    assert!((1190..=1230).contains(&at), "after 1200 ticks on the ground: {at}");
    let Some(Entity::Player(p)) = w.entity_map.get(&pid) else { panic!("the thrower") };
    assert!(p.fish_hook.is_none(), "the thrower forgets it");
}

#[test]
fn a_second_dry_sponge_next_to_the_water_a_first_one_takes_soaks_its_share_after_it() {
    // a dry sponge B stands in a dry world; water is then filled around (no updates, B stays dry), and a sponge A placed 3 cells away takes its water: the
    // cells it removes touch B, which hears of it while A is busy and takes the water that is left when A is done
    let mut w = sea(Backports::none().with(Feature::Sponge, true), 61, 60);
    w.set_block_with_metadata(3, 62, 0, 19, 0, 3);
    assert_eq!(w.get_block_metadata(3, 62, 0), 0, "no water yet: dry");
    for x in -12..=12 {
        for y in 60..64 {
            for z in -12..=12 {
                if (x, y, z) != (3, 62, 0) {
                    w.set_block_with_metadata(x, y, z, 9, 0, 0);
                }
            }
        }
    }
    assert_eq!(w.get_block_metadata(3, 62, 0), 0);
    assert!(w.set_block_with_metadata(0, 62, 0, 19, 0, 3));
    assert_eq!(w.get_block_metadata(0, 62, 0), 1, "A is wet");
    assert_eq!(w.get_block_metadata(3, 62, 0), 1, "B took its share after A");
    assert!(w.sponge_pending.is_empty() && !w.sponge_busy);
}
