//! DEEP-ENTITIES: items, orbs, drops of mobs and of a dead player, and the hopper that takes them, below y 0 behave as the same scene at
//! vanilla height does. Every scene is built twice: at `base` 64 in a world with vanilla bounds (the control) and at `base` -64 in a tall
//! world (the Deep); the states of every entity, tick by tick, agree but for the 128 blocks of the shift.
use super::*;
use crate::chunk::Chunk;
use crate::entity::{Entity, ItemEntity, MobKind, XpOrbEntity};
use crate::item::ItemStack;

const SHIFT: f64 = 128.0;

/// A world whose floor (stone, the block row `base - 1`) covers x, z -40..40, with the pen of the farm on it: interior x, z 0..=2, walls on
/// the ring one block out, 3 high, open at the top. `deep` makes the world tall (the rows reach down to -128).
fn scene(base: i32, deep: bool) -> World {
    let mut w = World::new(true);
    if deep {
        w.set_bounds(mc_worldgen_config::WorldBounds::TALL);
    }
    w.difficulty = 2;
    w.do_mob_spawning = false;
    for cx in -8..=8 {
        for cz in -8..=8 {
            w.insert_chunk(Chunk::empty(cx, cz));
        }
    }
    for x in -40..40 {
        for z in -40..40 {
            w.set_block_with_metadata(x, base - 1, z, 1, 0, 2);
        }
    }
    // a roof 5 over the floor: no daylight burns the control's zombies, no sky light differs between the two worlds
    for x in -40..40 {
        for z in -40..40 {
            w.set_block_with_metadata(x, base + 5, z, 1, 0, 2);
        }
    }
    for x in -1..=3 {
        for z in -1..=3 {
            if x == -1 || x == 3 || z == -1 || z == 3 {
                for y in base..base + 3 {
                    w.set_block_with_metadata(x, y, z, 1, 0, 2);
                }
            }
        }
    }
    // (the bands of the Deep wake on the first sweeps; the hopper and the like tick from then on)
    for _ in 0..12 {
        w.tick_sandbox(vec![(14.5, f64::from(base), 1.5)]);
    }
    w
}

fn add_player(w: &mut World, x: f64, y: f64, z: f64) -> u64 {
    let mut p = w.new_server_player("deep", (0, y as i32, 0), 0, 0);
    World::set_position_and_angles(&mut p.base, &mut p.living, x, y, z, 0.0, 0.0);
    p.base.on_ground = true;
    p.spawn_protection_ticks = 0;
    let pid = w.add_player_entity(Entity::Player(Box::new(p)));
    w.player_ids.push(pid);
    w.players.push((x, y, z));
    pid
}

type Row = Vec<(u64, u8, [f64; 6], bool)>;

/// Every entity but the players, by id: (id, kind, [x, y - base shift, z, velocity x y z], removed).
fn snapshot(w: &World, shift: f64) -> Row {
    let mut v: Row = w
        .entity_map
        .iter()
        .filter(|(_, e)| !matches!(e, Entity::Player(_)))
        .map(|(&id, e)| {
            let b = e.base();
            let kind = match e {
                Entity::Item(_) => 1,
                Entity::XpOrb(_) => 2,
                Entity::PathMob(_) => 3,
                _ => 9,
            };
            (id, kind, [b.x, b.y + shift, b.z, b.velocity_x, b.velocity_y, b.velocity_z], b.removed)
        })
        .collect();
    v.sort_by_key(|r| r.0);
    v
}

fn assert_same(vanilla: &[Row], deep: &[Row], what: &str) {
    assert_eq!(vanilla.len(), deep.len());
    for (t, (a, b)) in vanilla.iter().zip(deep).enumerate() {
        assert_eq!(a.len(), b.len(), "{what}: tick {t}: {} entities at vanilla height, {} in the Deep", a.len(), b.len());
        for (ra, rb) in a.iter().zip(b) {
            assert_eq!((ra.0, ra.1, ra.3), (rb.0, rb.1, rb.3), "{what}: tick {t}: the entity set differs");
            for k in 0..6 {
                assert!((ra.2[k] - rb.2[k]).abs() < 1e-7, "{what}: tick {t}: entity {} field {k}: {} at vanilla height, {} in the Deep", ra.0, ra.2[k], rb.2[k]);
            }
        }
    }
}

fn run(w: &mut World, ticks: usize, shift: f64, player: Option<(f64, f64, f64)>) -> Vec<Row> {
    let mut out = Vec::new();
    for _ in 0..ticks {
        w.tick_sandbox(player.into_iter().collect());
        out.push(snapshot(w, shift));
    }
    out
}

fn drop_items(w: &mut World, base: i32) {
    let b = base as f64;
    for k in 0..12usize {
        let (x, z) = (0.3 + (k % 4) as f64 * 0.7, 0.3 + (k / 4) as f64 * 0.9);
        let mut it = ItemEntity::new(x, b + 1.5 + (k % 3) as f64 * 0.4, z, ItemStack::new([280, 281, 282, 287, 288, 289, 295, 296, 297, 318, 319, 320][k], 1, 0));
        it.velocity_set = true;
        it.base.velocity_x = 0.03 * (k as f64 - 5.0);
        it.base.velocity_z = 0.02 * (5.0 - k as f64);
        w.add_entity_id(Entity::Item(it)).expect("the chunk is loaded");
    }
    // one inside the floor, one inside the pen's wall: both are pushed out of the block
    let mut it = ItemEntity::new(8.5, b - 0.7, 8.5, ItemStack::new(263, 3, 0));
    it.velocity_set = true;
    w.add_entity_id(Entity::Item(it)).unwrap();
    let mut it = ItemEntity::new(-0.5, b + 1.0, 1.5, ItemStack::new(264, 1, 0));
    it.velocity_set = true;
    w.add_entity_id(Entity::Item(it)).unwrap();
    for k in 0..4usize {
        w.add_entity_id(Entity::XpOrb(XpOrbEntity::new(0.5 + k as f64 * 0.5, b + 1.0, 1.0, 3, 77 + k as i64))).unwrap();
    }
}

#[test]
fn items_and_orbs_fall_slide_and_are_pushed_out_of_blocks_below_zero_as_above() {
    let mut rows = Vec::new();
    for (base, deep) in [(64, false), (-64, true)] {
        let mut w = scene(base, deep);
        let at = (14.5, f64::from(base), 1.5);
        add_player(&mut w, at.0, at.1, at.2);
        drop_items(&mut w, base);
        let shift = if deep { SHIFT } else { 0.0 };
        rows.push(run(&mut w, 80, shift, Some(at)));
    }
    let last = rows[0].last().unwrap();
    assert!(last.iter().filter(|r| r.1 == 1 && !r.3).count() >= 12, "the control still has its items");
    assert!(last.iter().any(|r| r.1 == 2), "and its orbs");
    assert_same(&rows[0], &rows[1], "items and orbs");
}

/// 12 zombies in the pen are killed (`/kill`); the drops of the mobs and the orbs fall where each died.
fn kill_crowd(base: i32, deep: bool) -> Vec<Row> {
    let mut w = scene(base, deep);
    let at = (14.5, f64::from(base), 1.5);
    add_player(&mut w, at.0, at.1, at.2);
    let mut ids = Vec::new();
    for i in 0..12usize {
        let (x, z) = (0.4 + (i % 3) as f64 * 0.9, 0.4 + ((i / 3) % 3) as f64 * 0.9 + (i / 9) as f64 * 0.05);
        let mut m = w.new_animal(MobKind::Zombie, x, f64::from(base), z);
        World::set_position_and_angles(&mut m.base, &mut m.living, x, f64::from(base), z, 0.0, 0.0);
        ids.push(w.add_entity_id(Entity::PathMob(m)).expect("the chunk is loaded"));
    }
    let shift = if deep { SHIFT } else { 0.0 };
    let mut rows = run(&mut w, 3, shift, Some(at));
    for id in ids {
        // (a hit by a player: the experience of the 20th tick)
        if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
            m.living.player_hit_timer = 100;
        }
        assert!(w.kill_entity(id));
    }
    rows.extend(run(&mut w, 70, shift, Some(at)));
    rows
}

#[test]
fn the_drops_of_killed_mobs_below_zero_fall_and_move_as_above() {
    let (vanilla, deep) = (kill_crowd(64, false), kill_crowd(-64, true));
    let last = vanilla.last().unwrap();
    assert!(last.iter().any(|r| r.1 == 1 && !r.3), "the control's zombies dropped items");
    assert_same(&vanilla, &deep, "the crowd's drops");
}

/// A player with a full-ish inventory is killed (`OutOfWorld`): the items scatter around the body, the orbs come 20 ticks later.
fn kill_player(base: i32, deep: bool) -> Vec<Row> {
    let mut w = scene(base, deep);
    let at = (1.5, f64::from(base), 1.5);
    let pid = add_player(&mut w, at.0, at.1, at.2);
    if let Some(Entity::Player(p)) = w.entity_map.get_mut(&pid) {
        for i in 0..9 {
            p.inventory.items[i] = Some(ItemStack::new(280 + i as i32, 1 + i as i32, 0));
        }
        p.xp_level = 5;
        p.living.random = mc_jvm::JavaRandom::new(99);
    }
    let shift = if deep { SHIFT } else { 0.0 };
    let mut rows = run(&mut w, 2, shift, Some(at));
    let Some(Entity::Player(mut p)) = w.entity_map.remove(&pid) else { panic!("the player") };
    w.player_take_damage(&mut p, mining::PlayerDamage::OutOfWorld, 1000.0);
    w.entity_map.insert(pid, Entity::Player(p));
    rows.extend(run(&mut w, 60, shift, Some(at)));
    rows
}

#[test]
fn the_items_of_a_dead_player_below_zero_scatter_and_land_as_above() {
    let (vanilla, deep) = (kill_player(64, false), kill_player(-64, true));
    let last = vanilla.last().unwrap();
    assert_eq!(last.iter().filter(|r| r.1 == 1 && !r.3).count(), 9, "the control's player dropped his nine stacks");
    assert_same(&vanilla, &deep, "the dead player's drops");
}

#[test]
fn a_hopper_below_zero_takes_the_item_lying_on_it_as_above() {
    let mut counts = Vec::new();
    for (base, deep) in [(64, false), (-64, true)] {
        let mut w = scene(base, deep);
        let at = (14.5, f64::from(base), 1.5);
        add_player(&mut w, at.0, at.1, at.2);
        // a hopper in the floor over a chest, the items dropped just over it
        w.set_block_with_metadata(1, base - 1, 1, 154, 0, 3);
        w.set_block_with_metadata(1, base - 2, 1, 54, 0, 3);
        for k in 0..5 {
            let mut it = ItemEntity::new(1.5, f64::from(base) + 0.5 + 0.2 * k as f64, 1.5, ItemStack::new(280 + k, 1, 0));
            it.velocity_set = true;
            w.add_entity_id(Entity::Item(it)).unwrap();
        }
        for _ in 0..80 {
            w.tick_sandbox(vec![at]);
        }
        let items = w.entity_map.values().filter(|e| matches!(e, Entity::Item(i) if !i.base.removed)).count();
        counts.push(items);
    }
    assert!(counts[0] < 5, "the control's hopper took some of the five items ({} left)", counts[0]);
    assert_eq!(counts[0], counts[1], "the hopper in the Deep took as many");
}

/// The lists of a chunk column hold an entity in the section its y says, clamped to 0..15 (`Chunk.addEntity`): below 0 that is section 0, and
/// the entity stays in its place in the list from tick to tick (it was taken out and put at the end of the list every tick: the clamped
/// section never equals the unclamped one the tick compares it with).
#[test]
fn an_entity_below_zero_keeps_its_place_in_its_chunks_list() {
    let mut w = scene(-64, true);
    let at = (14.5, -64.0, 1.5);
    add_player(&mut w, at.0, at.1, at.2);
    // two items resting on the floor in the Deep (y -64), one resting over it in the core band's section 0 at y 3
    let mut ids = Vec::new();
    for (x, y) in [(2.5, -63.5), (3.5, 3.0), (4.5, -63.5)] {
        let mut it = ItemEntity::new(x, y, 8.5, ItemStack::new(280, 1, 0));
        it.velocity_set = true;
        ids.push(w.add_entity_id(Entity::Item(it)).unwrap());
    }
    // (the one at y 3 is held by a stone block under it)
    w.set_block_with_metadata(3, 2, 8, 1, 0, 2);
    let order = |w: &World| -> Vec<u64> { w.entity_sections.get(&(0, 0)).unwrap()[0].iter().map(|e| e.id).filter(|id| ids.contains(id)).collect() };
    let first = order(&w);
    assert_eq!(first, ids);
    for _ in 0..5 {
        w.tick_sandbox(vec![at]);
        assert_eq!(order(&w), first, "the list order changed");
    }
}
