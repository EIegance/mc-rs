//! Crash fixes (np-reachability 2026-11-11): content that reaches a port gap must be skipped with a log line, never panic a tick.

use super::*;
use crate::block_entity::{MobSpawner, SpawnEntry};
use crate::chunk::Chunk;
use crate::entity::{Entity, MobKind, PlayerEntity, PrimedTntEntity};
use crate::nbt::{Nbt, NbtCompound};

/// A stone plateau (y 0..=63) over 3 x 3 chunks and a survival player standing at (8.5, 64, 8.5), in the world's entity map.
fn plateau() -> (World, PlayerEntity) {
    let mut w = World::new(true);
    let mut blocks = vec![0u8; 16 * 16 * 256];
    for bx in 0..16 {
        for bz in 0..16 {
            for y in 0..64 {
                blocks[bx << 11 | bz << 7 | y] = 1;
            }
        }
    }
    for cx in -1..=1 {
        for cz in -1..=1 {
            w.insert_chunk(Chunk::from_blocks(&blocks, cx, cz, true));
        }
    }
    w.spawn_point = (8, 63, 8);
    let mut p = w.new_server_player("t", (8, 64, 8), 0, 0);
    World::set_position_and_angles(&mut p.base, &mut p.living, 8.5, 64.0, 8.5, 0.0, 0.0);
    p.base.on_ground = true;
    let id = w.add_player_entity(Entity::Player(Box::new(p.clone())));
    p.base.id = id;
    w.player_ids.push(id);
    (w, p)
}

/// Ticks a golem spawner with `props` as its next entry (delay 0, one spawn) and returns the iron golems in the world after it.
fn spawner_with_entry(props: NbtCompound) -> usize {
    let (mut w, _p) = plateau();
    let mut s = MobSpawner {
        delay: 0,
        entity_type: "VillagerGolem".into(),
        spawn_count: 20,
        min_spawn_delay: 200,
        max_spawn_delay: 200,
        next_entry: Some(SpawnEntry { weight: 1, properties: Some(props), kind: "VillagerGolem".into() }),
        ..MobSpawner::default()
    };
    w.spawner_tick(&mut s, 10, 64, 10, mob_spawner::SpawnerOwner::Block);
    w.entity_map.values().filter(|e| matches!(e, Entity::PathMob(m) if m.kind == MobKind::IronGolem)).count()
}

#[test]
fn a_lit_tnt_falling_through_a_nether_portal_does_not_panic_the_client() {
    let (mut w, _p) = plateau();
    w.set_block_with_metadata(8, 70, 8, 90, 1, 0);
    let mut t = PrimedTntEntity::new(8.5, 70.0, 8.5);
    t.fuse = 80;
    let mut out = Vec::new();
    for _ in 0..10 {
        w.client_tnt_tick(&mut t, &mut out);
    }
    assert!(t.base.y < 70.0, "the TNT fell on through the portal block");
    assert_eq!(t.fuse, 70);
}

#[test]
fn a_spawner_entry_with_a_riding_mount_spawns_the_mob_alone() {
    let mut props = NbtCompound::new();
    let mut mount = NbtCompound::new();
    mount.put("id", Nbt::String("Pig".into()));
    props.put("Riding", Nbt::Compound(mount));
    assert!(spawner_with_entry(props) >= 1);
}

#[test]
fn a_spawner_entry_that_does_not_read_back_spawns_nothing() {
    let mut props = NbtCompound::new();
    props.put("id", Nbt::String("NoSuchEntity".into()));
    assert_eq!(spawner_with_entry(props), 0);
}

#[test]
fn a_snow_golem_spawner_spawns_a_snow_golem() {
    let (mut w, _p) = plateau();
    let mut s = MobSpawner { delay: 0, entity_type: "SnowMan".into(), spawn_count: 20, ..MobSpawner::default() };
    w.spawner_tick(&mut s, 10, 64, 10, mob_spawner::SpawnerOwner::Block);
    assert!(w.entity_map.values().any(|e| matches!(e, Entity::PathMob(m) if m.kind == MobKind::SnowGolem)));
}

#[test]
fn an_unknown_biome_id_has_the_plains_creature_list() {
    for id in [23, 40, 255, -1, i32::MAX] {
        assert_eq!(crate::populate::creature_entries(id), crate::populate::creature_entries(1), "biome {id}");
    }
}

#[test]
fn the_moon_size_of_a_negative_day_time_does_not_panic() {
    let mut w = World::new(true);
    for (t, size) in [(0, 1.0f32), (4 * 24000, 0.0), (9 * 24000, 0.75), (-24000, 0.75), (-3 * 24000, 0.25), (i64::MIN / 2, 1.0)] {
        w.day_time = t;
        let s = w.moon_size();
        if t != i64::MIN / 2 {
            assert_eq!(s, size, "day time {t}");
        }
    }
}

#[test]
fn healing_with_a_nan_max_health_does_not_panic_and_keeps_java_semantics() {
    // `MathHelper.clamp(v, 0, NaN)` returns v (both comparisons are false); Rust's `f32::clamp` panics on a NaN bound
    let w = World::new(true);
    let mut l = crate::entity::LivingBase::new(10.0, 0.0, 0.01, 0.5, w.entity_randoms);
    l.max_health = f32::NAN;
    World::living_heal(&mut l, 1.0);
    assert_eq!(l.health, 11.0);
    // and with a finite maximum it still caps
    l.max_health = 12.0;
    World::living_heal(&mut l, 5.0);
    assert_eq!(l.health, 12.0);
}

/// An item's "moved to another block" test truncates x and z as vanilla's `(int)` does in every world; only y floors below row 0 (the
/// Deep). x -0.2 -> 0.3 is one column (0) by truncation, two by flooring: no merge on that tick; -1.2 -> -0.2 changes the column.
#[test]
fn an_item_changes_cells_by_truncation_in_x_and_z() {
    use crate::entity::ItemEntity;
    use crate::item::ItemStack;
    for deep in [false, true] {
        for (from, to, moved) in [(-0.2, 0.3, false), (-1.2, -0.2, true), (0.2, -0.3, false), (0.3, 1.1, true)] {
            for axis in 0..2 {
                let mut w = World::new(true);
                if deep {
                    w.set_bounds(mc_worldgen_config::WorldBounds::TALL);
                }
                for cx in -1..=1 {
                    for cz in -1..=1 {
                        w.insert_chunk(Chunk::empty(cx, cz));
                    }
                }
                let (x, z, lx, lz) = if axis == 0 { (to, 0.5, from, 0.5) } else { (0.5, to, 0.5, from) };
                let other = ItemEntity::new(x, 64.5, z, ItemStack::new(263, 1, 0));
                w.add_entity_id(Entity::Item(other));
                let mut it = ItemEntity::new(x, 64.5, z, ItemStack::new(263, 1, 0));
                it.base.ticks = 1;
                w.item_tick_rest(&mut it, lx, 64.5, lz);
                assert_eq!(it.base.removed, moved, "deep {deep}, axis {axis}, {from} -> {to}");
            }
        }
    }
}

/// Below row 0 the y cell is the floor (-3.5 -> -3.0 changes rows -4 -> -3; a cast would read -3 and -3), above it the cast.
#[test]
fn an_item_changes_rows_by_floor_below_zero() {
    use crate::entity::ItemEntity;
    use crate::item::ItemStack;
    let mut w = World::new(true);
    w.set_bounds(mc_worldgen_config::WorldBounds::TALL);
    for cx in -1..=1 {
        for cz in -1..=1 {
            w.insert_chunk(Chunk::empty(cx, cz));
        }
    }
    w.add_entity_id(Entity::Item(ItemEntity::new(0.5, -3.0, 0.5, ItemStack::new(263, 1, 0))));
    let mut it = ItemEntity::new(0.5, -3.0, 0.5, ItemStack::new(263, 1, 0));
    it.base.ticks = 1;
    w.item_tick_rest(&mut it, 0.5, -3.5, 0.5);
    assert!(it.base.removed, "the row changed: merged");
}

/// A comparator reads a barrel (207) through its block entity: a barrel whose block entity is missing or of another kind reads as empty (0), no panic.
#[test]
fn a_barrel_with_a_foreign_or_missing_block_entity_gives_signal_zero() {
    use crate::block_entity::{BlockEntity, FurnaceBlockEntity};
    let (mut w, _p) = plateau();
    w.set_block_with_metadata(8, 70, 8, 207, 0, 0);
    assert_eq!(w.analog_signal(207, 8, 70, 8), Some(0), "no block entity");
    w.set_block_entity(8, 70, 8, BlockEntity::Furnace(FurnaceBlockEntity::default()));
    assert_eq!(w.analog_signal(207, 8, 70, 8), Some(0), "a furnace's block entity is not a barrel");
}
