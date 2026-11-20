//! The server tick loop without players (D42) against the original: seed 42 with structures, World.random as
//! generation left it (reproduced since D47), then 400 x `ServerWorld.tick()`
//! (worldticks.golden, ServerProbe ticks mode). After every tick: time, World.random's state, weather, ambient
//! darkness and the number of pending scheduled ticks; at the end every saved chunk byte for byte (entities masked).

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::nbt::{self, Nbt, NbtCompound};
use mc_golden::load;
use mc_jvm::JString;


#[test]
fn server_ticks_match_oracle() {
    check("worldticks.golden", 42, 400);
}

/// A jungle temple at spawn: its tripwire hooks' scheduled ticks run.
#[test]
fn server_ticks_match_oracle_jungle_temple() {
    check("worldticks53.golden", 53, 600);
}

/// A plains village through a whole day and night: ambient darkness changes, the village siege's midnight draw.
#[test]
fn server_ticks_match_oracle_day_and_night() {
    check("worldticks3.golden", 3, 24100);
}

/// 60 fires lit around spawn (seed 3: trees and a village), then 1200 ticks: fire ageing, burning, spreading.
#[test]
fn fire_matches_oracle() {
    check_with("worldfire.golden", 3, 1200, true);
}

/// A player at spawn (seed 3: village, forest): random ticks around it, light checks, light gaps, the cave sound.
#[test]
fn random_ticks_match_oracle() {
    check_full("worldplayer.golden", 3, 600, false, true);
}

/// A player in seed 24 (jungle: vines, cocoa; snow) for 6000 ticks.
#[test]
fn random_ticks_match_oracle_jungle() {
    check_full("worldplayer24.golden", 24, 6000, false, true);
}

/// Entities ticked too (`tick` then `tickEntities`): the falling blocks the scheduled ticks left by generation spawn
/// (seed 3: up to ~2000 at once), with `Entity.move` and block collisions; items they drop.
#[test]
fn falling_blocks_match_oracle() {
    check_impl("worldfalling.golden", 3, 1300, false, false, false, "entities");
}

#[test]
fn falling_blocks_match_oracle_seed42() {
    check_impl("worldfalling42.golden", 42, 1300, false, false, false, "entities");
}

/// The probe's `fallSetups` (see ServerProbe.fallSetups): falling-block targets, Random(79).
fn fall_setups(world: &mut mc_core::world::World, spawn: (i32, i32)) -> [usize; 15] {
    let r = mc_jvm::JavaRandom::new(79);
    let (sx, sz) = spawn;
    let mut counts = [0usize; 15];
    for _ in 0..160 {
        let x = sx - 40 + r.next_int_bounded(81);
        let z = sz - 40 + r.next_int_bounded(81);
        let kind = r.next_int_bounded(15);
        let y = top_of(world, x, z);
        if !(2..=240).contains(&y) {
            continue;
        }
        counts[kind as usize] += 1;
        let mut t = y;
        match kind {
            0 => {
                world.set_block_with_metadata(x, y, z, 85, 0, 3);
                if r.next_boolean() {
                    world.set_block_with_metadata(x + 1, y, z, 85, 0, 3);
                }
            }
            1 => {
                let m = r.next_int_bounded(8);
                world.set_block_with_metadata(x, y, z, 78, m, 3);
            }
            2 => {
                let m = if r.next_boolean() { 8 } else { 0 };
                world.set_block_with_metadata(x, y, z, 44, m, 3);
            }
            3 => {
                world.set_block_with_metadata(x, y + 1, z, 30, 0, 3);
                t = y + 1;
            }
            4 => {
                world.set_block_with_metadata(x, y, z, 171, 0, 3);
            }
            5 => {
                world.set_block_with_metadata(x, y, z, 88, 0, 3);
            }
            6 => {
                world.set_block_with_metadata(x, y, z, 60, 0, 3);
            }
            7 => {
                world.set_block_with_metadata(x, y, z, 50, 0, 3);
            }
            8 => {
                world.set_block_with_metadata(x, y, z, 9, 0, 3);
            }
            9 => {
                world.set_block_with_metadata(x, y, z, 9, 0, 3);
                world.set_block_with_metadata(x, y + 1, z, 111, 0, 3);
                t = y + 1;
            }
            10..=12 => {
                world.set_block_with_metadata(x, y, z, 85, 0, 3);
                if kind == 10 {
                    world.set_block_with_metadata(x + 1, y, z, 1, 0, 3);
                } else if kind == 11 {
                    world.set_block_with_metadata(x + 1, y, z, 86, 0, 3);
                } else {
                    let m = r.next_int_bounded(8);
                    world.set_block_with_metadata(x + 1, y, z, 107, m, 3);
                }
            }
            13 => {
                world.set_block_with_metadata(x, y, z, 81, 0, 3);
            }
            _ => {
                world.set_block_with_metadata(x, y + 3, z, 12, 0, 3);
                world.set_block_with_metadata(x, y + 4, z, 171, 0, 3);
                t = y + 4;
            }
        }
        let block = if r.next_boolean() { 12 } else { 13 };
        let h = t + 3 + r.next_int_bounded(6);
        world.set_block_with_metadata(x, h, z, block, 0, 3);
    }
    counts
}

/// The probe's `itemSetups` (see ServerProbe.itemSetups): item targets, Random(81).
fn item_setups(world: &mut mc_core::world::World, spawn: (i32, i32)) -> [usize; 11] {
    let r = mc_jvm::JavaRandom::new(81);
    let (sx, sz) = spawn;
    let mut counts = [0usize; 11];
    let item = |w: &mut mc_core::world::World, x: f64, y: f64, z: f64, id: i32, count: i32, damage: i32| {
        let e = mc_core::entity::ItemEntity::new(x, y, z, mc_core::item::ItemStack::new(id, count, damage));
        w.add_entity(mc_core::entity::Entity::Item(e));
    };
    for _ in 0..140 {
        let x = sx - 40 + r.next_int_bounded(81);
        let z = sz - 40 + r.next_int_bounded(81);
        let kind = r.next_int_bounded(11);
        let count = 1 + r.next_int_bounded(3);
        let y = top_of(world, x, z);
        if !(2..=240).contains(&y) {
            continue;
        }
        counts[kind as usize] += 1;
        let mut lift = 0.0;
        match kind {
            1 => {
                world.set_block_with_metadata(x, y, z, 8, 0, 3);
            }
            2 => {
                world.set_block_with_metadata(x, y, z, 10, 0, 3);
            }
            3 => {
                world.set_block_with_metadata(x, y, z, 51, 0, 3);
            }
            4 => {
                world.set_block_with_metadata(x, y - 1, z, 79, 0, 3);
                lift = 1.0;
            }
            5 => {
                world.set_block_with_metadata(x, y, z, 1, 0, 3);
            }
            7 => {
                world.set_block_with_metadata(x, y, z, 81, 0, 3);
                lift = 1.2;
            }
            _ => {}
        }
        let (fx, fy, fz) = (x as f64, y as f64, z as f64);
        if kind == 8 {
            item(world, fx + 0.5, fy + 0.5, fz + 0.5, 4, 40, 0);
            item(world, fx + 0.8, fy + 0.5, fz + 0.5, 4, 40, 0);
        } else if kind == 9 {
            item(world, fx + 0.5, fy + 0.5, fz + 0.5, 35, count, 0);
            item(world, fx + 0.8, fy + 0.5, fz + 0.5, 35, count, 1);
            item(world, fx + 0.5, fy + 0.5, fz + 0.8, 35, 1, 0);
        } else {
            item(world, fx + 0.5, fy + 0.5 + lift, fz + 0.5, 4, count, 0);
            if kind == 6 || kind == 10 {
                item(world, fx + 0.8, fy + 0.5, fz + 0.5, 4, count, 0);
            }
            if kind == 10 {
                item(world, fx + 1.1, fy + 0.5, fz + 0.5, 4, 1, 0);
            }
        }
    }
    counts
}

/// The probe's `lateSand`: five sand blocks at y 200 after tick 1190, Random(80).
fn late_sand(world: &mut mc_core::world::World, spawn: (i32, i32)) {
    let r = mc_jvm::JavaRandom::new(80);
    for _ in 0..5 {
        let x = spawn.0 - 20 + r.next_int_bounded(41);
        let z = spawn.1 - 20 + r.next_int_bounded(41);
        world.set_block_with_metadata(x, 200, z, 12, 0, 3);
    }
}

fn top_of(world: &mut mc_core::world::World, x: i32, z: i32) -> i32 {
    let mut y = 255;
    while y > 0 && world.get_block(x, y - 1, z) == 0 {
        y -= 1;
    }
    y
}

/// A thunderstorm around the player (seed 24, 18000 ticks): lightning bolts where the random tick LCG lands in rain.
#[test]
fn thunder_matches_oracle() {
    check_impl("worldthunder.golden", 24, 18000, false, true, false, "thunder");
}

/// `Inventory.setItem` on the container at a position (chest, trapped chest, dispenser, dropper), as the probe does.
#[allow(clippy::too_many_arguments)]
fn set_container_item(world: &mut mc_core::world::World, x: i32, y: i32, z: i32, slot: i32, id: i32, count: i32, meta: i32) {
    let stack = mc_core::item::ItemStack::new(id, count, meta);
    match world.get_block(x, y, z) {
        54 | 146 => world.chest_set_item(x, y, z, slot, stack),
        61 | 62 => world.furnace_set_item(x, y, z, slot, stack),
        154 => world.hopper_set_item(x, y, z, slot, stack),
        23 | 158 => world.dispenser_set_item(x, y, z, slot, stack),
        other => panic!("no container ported for block {other}"),
    }
}

/// The probe's `circuitHash` over the given areas: blocks, metadata, comparator outputs and furnace states, y 199..202.
fn circuit_hash(world: &mut mc_core::world::World, areas: &[(i32, i32)]) -> i64 {
    let mut h: i64 = 0;
    for &(ax, az) in areas {
        for x in ax - 1..=ax + 8 {
            for z in az - 1..=az + 8 {
                for y in 199..=202 {
                    h = h.wrapping_mul(31).wrapping_add(world.get_block(x, y, z) as i64);
                    h = h.wrapping_mul(31).wrapping_add(world.get_block_metadata(x, y, z) as i64);
                    let bid = world.get_block(x, y, z);
                    if bid == 149 || bid == 150 {
                        if let Some(mc_core::block_entity::BlockEntity::Comparator(o)) = world.get_block_entity(x, y, z) {
                            h = h.wrapping_mul(31).wrapping_add(*o as i64);
                        }
                    }
                    if bid == 25 {
                        match world.get_block_entity(x, y, z) {
                            Some(mc_core::block_entity::BlockEntity::Note { note, powered }) => {
                                h = h.wrapping_mul(31).wrapping_add(*powered as i64);
                                h = h.wrapping_mul(31).wrapping_add(*note as i64);
                            }
                            other => panic!("note block without its block entity: {other:?}"),
                        }
                    }
                    if matches!(bid, 54 | 146 | 23 | 158 | 154) {
                        use mc_core::block_entity::BlockEntity as B;
                        let (cooldown, slots) = match world.get_block_entity(x, y, z) {
                            Some(B::Chest(c)) => (None, c.inventory.clone()),
                            Some(B::Dispenser(d)) | Some(B::Dropper(d)) => (None, d.inventory.clone()),
                            Some(B::Hopper(hb)) => (Some(hb.transfer_cooldown), hb.inventory.clone()),
                            other => panic!("container without its block entity: {other:?}"),
                        };
                        if let Some(c) = cooldown {
                            h = h.wrapping_mul(31).wrapping_add(c as i64);
                        }
                        for slot in &slots {
                            match slot {
                                None => h = h.wrapping_mul(31).wrapping_add(-1),
                                Some(s) => {
                                    h = h.wrapping_mul(31).wrapping_add(s.id as i64);
                                    h = h.wrapping_mul(31).wrapping_add(s.size as i64);
                                    h = h.wrapping_mul(31).wrapping_add(s.metadata as i64);
                                }
                            }
                        }
                    }
                    if bid == 61 || bid == 62 {
                        if let Some(mc_core::block_entity::BlockEntity::Furnace(f)) = world.get_block_entity(x, y, z) {
                            let mut mix = |v: i64| h = h.wrapping_mul(31).wrapping_add(v);
                            mix(f.fuel_time as i64);
                            mix(f.cook_time as i64);
                            for slot in &f.inventory {
                                match slot {
                                    None => mix(-1),
                                    Some(s) => {
                                        mix(s.id as i64);
                                        mix(s.size as i64);
                                        mix(s.metadata as i64);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    h
}

/// Random redstone circuits (seed 42, no player): 24 areas of wire, repeaters, torches, lamps, levers and redstone blocks
/// with timed changes, replayed from the recorded set-ups; the blocks of all areas hashed after every tick.
#[test]
fn circuits_match_oracle() {
    check_impl("worldcircuits.golden", 42, 300, false, false, false, "circuits");
}

/// Furnaces smelting and burning (seed 42, entity ticks): 80 furnaces with random inputs, fuels and outputs, timed slot
/// changes, comparators and lamps; the set-ups are replayed from the golden, the furnace states hashed every tick.
#[test]
fn furnaces_match_oracle() {
    check_impl("worldfurnaces.golden", 42, 800, false, false, false, "furnaces");
}

/// Hoppers (seed 42, entity ticks): 40 areas of chests, furnaces, dispensers, droppers and hoppers in chains, item
/// entities dropped onto hoppers, switched redstone, comparators; replayed from the golden, container states hashed every tick.
#[test]
fn hoppers_match_oracle() {
    check_impl("worldhoppers.golden", 42, 600, false, false, false, "hoppers");
}

/// Dispensers and droppers firing (seed 42, entity ticks): 80 of them with pinned Randoms, random contents and facings,
/// switched power; droppers into chests / hoppers / air. Replayed from the golden.
#[test]
fn dispensers_match_oracle() {
    check_impl("worlddispensers.golden", 42, 500, false, false, false, "dispensers");
}

/// Bats (seed 42, boot Random): 41 in 16 closed stone boxes, roosting or flying, water floors, ceiling holes, ceiling
/// blocks removed for a while (D74).
#[test]
fn bats_match_oracle() {
    check_impl("worldbats.golden", 42, 400, false, false, false, "bats");
}

/// Chickens (seed 42, boot Random): 12 pens with obstacles and pools, chickens spawned in waves; goals, path
/// finding, navigation, pushing (D75).
#[test]
fn chickens_match_oracle() {
    check_impl("worldchickens.golden", 42, 400, false, false, false, "chickens");
}

/// Chickens, pigs, cows, sheep (seed 42, boot Random): 12 pens, one kind each, in waves up to tick 900, 1100 ticks
/// (entities stop ticking after 1200 without players); sheep eat grass (D76).
#[test]
fn animals_match_oracle() {
    check_impl("worldanimals.golden", 42, 1100, false, false, false, "animals");
}

/// Zombies (seed 42, boot Random): 12 pens, half roofed, pools, cacti; in waves; burning in daylight (D78).
#[test]
fn zombies_match_oracle() {
    check_impl("worldzombies.golden", 42, 1100, false, false, false, "zombies");
}

/// Skeletons and creepers (seed 42, boot Random): 12 pens, roofed in pairs, pools, drops from the air; sunlight
/// avoidance and escape, burning, creeper fuses (D79).
#[test]
fn monsters_match_oracle() {
    check_impl("worldmonsters.golden", 42, 1100, false, false, false, "monsters");
}

/// Redstone contraptions (seed 42, boot Random, entity ticks): 96 areas of 16 kinds - quasi-connectivity, short
/// pulses, pulse shaping, clocks, pistons moving redstone, hopper clocks, lamps, note blocks, TNT, doors, levers and
/// buttons used, plates and tripwire with items, daylight sensors (D81).
#[test]
fn redstone_matches_oracle() {
    check_impl("worldredstone.golden", 42, 600, false, false, false, "redstone");
}

/// Spiders (seed 42, boot Random): 12 pens with cobwebs, pools, blocks to climb; the old AI (D82).
#[test]
fn spiders_match_oracle() {
    check_impl("worldspiders.golden", 42, 1100, false, false, false, "spiders");
}

/// Drowning, lava and the void for living entities (seed 42, boot Random): 12 pens (D82).
#[test]
fn hazards_match_oracle() {
    check_impl("worldhazards.golden", 42, 1100, false, false, false, "hazards");
}

/// Squids (seed 42, boot Random): flooded, half flooded and dry pens (D83).
#[test]
fn squids_match_oracle() {
    check_impl("worldsquids.golden", 42, 1100, false, false, false, "squids");
}

/// Primed TNT and explosions (seed 42): 16 TNT sites with chains, items, sand, a powered TNT block.
#[test]
fn tnt_matches_oracle() {
    check_impl("worldtnt.golden", 42, 400, false, false, false, "tnt");
}

/// Fire burning TNT (seed 42): 14 sites, 600 ticks, entity ticks.
#[test]
fn fire_tnt_matches_oracle() {
    check_impl("worldfiretnt.golden", 42, 600, false, false, false, "firetnt");
}

/// Pistons (seed 42): 40 machines with block events, moving blocks and pushed items, 600 ticks, entity ticks.
#[test]
fn pistons_match_oracle() {
    check_impl("worldpistons.golden", 42, 600, false, false, false, "pistons");
}

/// The probe's `pistonSetups` (see ServerProbe.pistonSetups): Random(86). Returns the machines by kind and the power
/// changes {tick, x, y, z, block}.
fn piston_setups(world: &mut mc_core::world::World, spawn: (i32, i32)) -> ([usize; 9], Vec<[i32; 5]>) {
    use mc_core::entity::{Entity, ItemEntity};
    let r = mc_jvm::JavaRandom::new(86);
    let (sx, sz) = spawn;
    let (dxs, dys, dzs) = ([0, 0, 0, 0, -1, 1], [-1, 1, 0, 0, 0, 0], [0, 0, -1, 1, 0, 0]);
    let pushed = [1, 3, 4, 5, 20, 35, 17, 82];
    let plants = [37, 38, 31, 6];
    let blockers = [49, 7, 54, 61];
    let heavy = [12, 13, 18, 78, 46, 81, 86];
    let mut counts = [0usize; 9];
    let mut actions = Vec::new();
    for k in 0..40 {
        let x = sx - 40 + r.next_int_bounded(81);
        let z = sz - 40 + r.next_int_bounded(81);
        let kind = r.next_int_bounded(9);
        let mut f = 2 + r.next_int_bounded(4);
        let unpower = r.next_int_bounded(4);
        let repower = r.next_boolean();
        let extra: i32;
        let mut extra2 = 0;
        match kind {
            0 => extra = r.next_int_bounded(2),
            1 => extra = 1 + r.next_int_bounded(5),
            2 | 6 => extra = r.next_int_bounded(8),
            3 => extra = 12 + r.next_int_bounded(2),
            4 | 5 => extra = r.next_int_bounded(4),
            8 => extra = r.next_int_bounded(7),
            _ => {
                extra = r.next_int_bounded(2);
                extra2 = 1 + r.next_int_bounded(4);
            }
        }
        let mut y = top_of(world, x, z) + 2;
        if !(4..=200).contains(&y) {
            continue;
        }
        counts[kind as usize] += 1;
        if kind == 7 {
            f = if extra == 0 { 1 } else { 0 };
            if f == 0 {
                y += 6;
            }
        }
        let d = f as usize;
        for i in -1..=15 {
            let (cx, cy, cz) = (x + dxs[d] * i, y + dys[d] * i, z + dzs[d] * i);
            if (1..255).contains(&cy) && world.get_block(cx, cy, cz) != 0 {
                world.set_block_with_metadata(cx, cy, cz, 0, 0, 2);
            }
        }
        let (mut px, mut py, mut pz) = (x - dxs[d], y - dys[d], z - dzs[d]);
        if kind == 7 {
            (px, py, pz) = (x + 1, y, z);
            if world.get_block(px, py, pz) != 0 {
                world.set_block_with_metadata(px, py, pz, 0, 0, 2);
            }
        }
        let (fx, fy, fz) = (x + dxs[d], y + dys[d], z + dzs[d]);
        if kind == 2 {
            world.set_block_with_metadata(x, y, z, 29, f, 3);
            world.set_block_with_metadata(fx, fy, fz, pushed[extra as usize], 0, 3);
        } else if kind == 6 {
            world.set_block_with_metadata(x, y, z, 33, f, 3);
            world.set_block_with_metadata(fx, fy, fz, 29, f, 3);
            world.set_block_with_metadata(fx + dxs[d], fy + dys[d], fz + dzs[d], pushed[extra as usize], 0, 3);
        } else {
            world.set_block_with_metadata(x, y, z, 33, f, 3);
            if kind == 0 {
                if extra == 1 {
                    let stack = mc_core::item::ItemStack::new(4, 1 + (k % 3), 0);
                    world.add_entity(Entity::Item(ItemEntity::new(fx as f64 + 0.5, fy as f64 + 0.5, fz as f64 + 0.5, stack)));
                }
            } else if kind == 1 || kind == 3 || kind == 7 {
                let n = if kind == 7 { extra2 } else { extra };
                for i in 1..=n {
                    let id = if kind == 3 { 1 } else { pushed[((extra * 3 + i + k) & 7) as usize] };
                    world.set_block_with_metadata(x + dxs[d] * i, y + dys[d] * i, z + dzs[d] * i, id, 0, 3);
                }
            } else if kind == 4 {
                world.set_block_with_metadata(fx, fy - 1, fz, 3, 0, 3);
                let p = plants[extra as usize];
                world.set_block_with_metadata(fx, fy, fz, p, if p == 31 { 1 } else { 0 }, 3);
            } else if kind == 5 {
                world.set_block_with_metadata(fx, fy, fz, blockers[extra as usize], 0, 3);
            } else if kind == 8 {
                let h = heavy[extra as usize];
                world.set_block_with_metadata(fx, fy, fz, h, if h == 78 { 3 } else { 0 }, 3);
                world.set_block_with_metadata(fx + dxs[d], fy + dys[d], fz + dzs[d], 12, 0, 3);
            }
        }
        world.set_block_with_metadata(px, py, pz, 152, 0, 3);
        let mut unpower = unpower;
        if (kind == 2 || kind == 6) && k % 2 == 0 {
            unpower = 1;
        }
        if k % 7 == 3 {
            unpower = 4;
        }
        if unpower != 0 {
            let t = match unpower {
                1 => 2,
                2 => 3,
                4 => 1,
                _ => 12,
            };
            actions.push([t, px, py, pz, 0]);
            if repower {
                actions.push([if k % 5 == 0 { t } else { t + 9 }, px, py, pz, 152]);
            }
        }
    }
    (counts, actions)
}

/// The probe's `pistonState`: the moving block entities in the world's list, in order.
fn piston_state(world: &mc_core::world::World) -> (i32, i64) {
    let mut h: i64 = 0;
    let mut n = 0;
    for m in world.moving_list.iter() {
        let m = m.lock().unwrap();
        n += 1;
        for v in [m.x, m.y, m.z, m.moved_block, m.moved_metadata, m.facing, m.extending as i32] {
            h = h.wrapping_mul(31).wrapping_add(v as i64);
        }
        for v in [m.progress, m.last_progress] {
            h = h.wrapping_mul(31).wrapping_add(v.to_bits() as i32 as i64);
        }
        h = h.wrapping_mul(31).wrapping_add(m.removed as i64);
    }
    (n, h)
}

/// Powered, activator and detector rails (seed 3, a player at spawn): 40 lines with power blocks, random ticks.
#[test]
fn rails_match_oracle() {
    check_impl("worldrails.golden", 3, 300, false, true, false, "rails");
}

/// The probe's `railSetups` (see ServerProbe.railSetups): Random(87). Returns the lines by power kind and the power
/// changes {tick, x, y, z, block}.
fn rail_setups(world: &mut mc_core::world::World, spawn: (i32, i32)) -> ([usize; 3], Vec<[i32; 5]>) {
    let r = mc_jvm::JavaRandom::new(87);
    let (sx, sz) = spawn;
    let kinds = [27, 27, 27, 27, 66, 157, 28, 27];
    let mut counts = [0usize; 3];
    let mut actions = Vec::new();
    for _ in 0..40 {
        let x = sx - 40 + r.next_int_bounded(81);
        let z = sz - 40 + r.next_int_bounded(81);
        let axis = r.next_int_bounded(2);
        let len = 4 + r.next_int_bounded(12);
        let slope = r.next_int_bounded(3);
        let pure = r.next_int_bounded(3) == 0;
        let (mut ty, mut meta) = (Vec::new(), Vec::new());
        for _ in 0..len {
            let mut t = kinds[r.next_int_bounded(8) as usize];
            let pb = r.next_int_bounded(4);
            let mut m = if pb == 0 && t != 66 { 8 } else { 0 };
            if pure {
                t = 27;
                m = 0;
            }
            ty.push(t);
            meta.push(m);
        }
        let power = r.next_int_bounded(3);
        let side = if power == 1 { r.next_int_bounded(len) } else { 0 };
        let change = r.next_int_bounded(3);
        let back = r.next_boolean();
        let y = top_of(world, x, z);
        if !(3..=200).contains(&y) {
            continue;
        }
        counts[power as usize] += 1;
        let (mut px, mut py, mut pz) = (0, 0, 0);
        let (mut mx, mut my, mut mz) = (0, 0, 0);
        for i in 0..len {
            let (cx, cz) = if axis == 0 { (x + i, z) } else { (x, z + i) };
            let cy = y + match slope {
                1 => i / 3,
                2 => (len - 1 - i) / 3,
                _ => 0,
            };
            if i == len / 2 {
                (mx, my, mz) = (cx, cy, cz);
            }
            world.set_block_with_metadata(cx, cy - 1, cz, 4, 0, 3);
            world.set_block_with_metadata(cx, cy, cz, ty[i as usize], meta[i as usize], 3);
            if power == 1 && i == side {
                (px, pz) = if axis == 0 { (cx, cz + 1) } else { (cx + 1, cz) };
                py = cy;
            }
            if power == 2 && i == len - 1 {
                (px, pz) = if axis == 0 { (cx + 1, cz) } else { (cx, cz + 1) };
                py = cy;
            }
        }
        if power != 0 {
            world.set_block_with_metadata(px, py, pz, 152, 0, 3);
            if change != 0 {
                let t = if change == 1 { 3 } else { 8 };
                actions.push([t, px, py, pz, 0]);
                if back {
                    actions.push([t + 5, px, py, pz, 152]);
                } else if change == 2 {
                    actions.push([t + 1, mx, my, mz, 0]);
                } else {
                    actions.push([t + 2, mx, my - 1, mz, 0]);
                }
            }
        }
    }
    (counts, actions)
}

/// The probe's `fireTntSetups` (see ServerProbe.fireTntSetups): Random(85).
fn fire_tnt_setups(world: &mut mc_core::world::World, spawn: (i32, i32)) -> [usize; 8] {
    let r = mc_jvm::JavaRandom::new(85);
    let (sx, sz) = spawn;
    let mut counts = [0usize; 8];
    for _ in 0..48 {
        let x = sx - 40 + r.next_int_bounded(81);
        let z = sz - 40 + r.next_int_bounded(81);
        let kind = r.next_int_bounded(8);
        let y = top_of(world, x, z);
        if !(2..=240).contains(&y) {
            continue;
        }
        counts[kind as usize] += 1;
        let mut set = |dx: i32, dy: i32, id: i32| {
            world.set_block_with_metadata(x + dx, y + dy, z, id, 0, 3);
        };
        match kind {
            7 => {
                set(1, 0, 46);
                let row: [(i32, i32); 20] = [
                    (22, 0),
                    (41, 0),
                    (42, 0),
                    (45, 0),
                    (57, 0),
                    (87, 0),
                    (88, 0),
                    (112, 0),
                    (121, 0),
                    (133, 0),
                    (172, 0),
                    (173, 0),
                    (159, 3),
                    (155, 0),
                    (155, 3),
                    (155, 1),
                    (153, 0),
                    (113, 0),
                    (114, 0),
                    (156, 0),
                ];
                for (i, (id, meta)) in row.iter().enumerate() {
                    let i = i as i32;
                    world.set_block_with_metadata(x - 2 + i % 6, y + i / 6 - 1, z + 1 + (i % 2), *id, *meta, 3);
                }
            }
            6 => {
                set(1, 0, 46);
                let row: [(i32, i32); 13] =
                    [(52, 0), (101, 0), (102, 0), (103, 0), (86, 0), (91, 0), (99, 14), (100, 14), (110, 0), (60, 0), (98, 2), (170, 0), (19, 0)];
                for (i, (id, meta)) in row.iter().enumerate() {
                    let i = i as i32;
                    world.set_block_with_metadata(x - 2 + i % 6, y + i / 6 - 1, z + 1 + (i % 2), *id, *meta, 3);
                }
            }
            5 => {
                set(1, 0, 46);
                let row: [(i32, i32); 20] = [
                    (21, 0),
                    (16, 0),
                    (56, 0),
                    (73, 0),
                    (74, 0),
                    (15, 0),
                    (14, 0),
                    (129, 0),
                    (24, 1),
                    (24, 2),
                    (5, 1),
                    (5, 3),
                    (44, 3),
                    (43, 2),
                    (126, 1),
                    (35, 11),
                    (47, 0),
                    (89, 0),
                    (20, 0),
                    (53, 0),
                ];
                for (i, (id, meta)) in row.iter().enumerate() {
                    let i = i as i32;
                    world.set_block_with_metadata(x - 2 + i % 6, y + i / 6 - 1, z + 1 + (i % 2), *id, *meta, 3);
                }
            }
            0 => set(1, 0, 46),
            1 => {
                set(1, 0, 46);
                set(1, 1, 46);
                set(-1, 0, 5);
            }
            2 => {
                set(-1, 0, 46);
                set(1, 0, 46);
            }
            3 => {
                for d in 1..=3 {
                    set(0, d, 46);
                }
            }
            _ => {
                for d in 1..=4 {
                    set(d, 0, 46);
                }
            }
        }
        world.set_block_with_metadata(x, y, z, 51, 0, 3);
    }
    counts
}

/// The probe's `tntSetups` (see ServerProbe.tntSetups): Random(83), 40 sites.
fn tnt_setups(world: &mut mc_core::world::World, spawn: (i32, i32)) -> [usize; 8] {
    use mc_core::entity::{Entity, ItemEntity, PrimedTntEntity};
    let r = mc_jvm::JavaRandom::new(83);
    let (sx, sz) = spawn;
    let mut counts = [0usize; 8];
    let item = |w: &mut mc_core::world::World, x: f64, y: f64, z: f64, count: i32| {
        w.add_entity(Entity::Item(ItemEntity::new(x, y, z, mc_core::item::ItemStack::new(4, count, 0))));
    };
    for _ in 0..40 {
        let x = sx - 40 + r.next_int_bounded(81);
        let z = sz - 40 + r.next_int_bounded(81);
        let kind = r.next_int_bounded(8);
        let y = top_of(world, x, z);
        if !(2..=240).contains(&y) {
            continue;
        }
        counts[kind as usize] += 1;
        let (fx, fy, fz) = (x as f64, y as f64, z as f64);
        world.add_entity(Entity::PrimedTnt(PrimedTntEntity::new(fx + 0.5, fy, fz + 0.5)));
        match kind {
            7 => {
                let ty = r.next_int_bounded(3);
                if ty == 0 {
                    let m = r.next_int_bounded(8);
                    world.set_block_with_metadata(x + 1, y, z, 53, m, 3);
                } else if ty == 1 {
                    let m = r.next_int_bounded(6);
                    world.set_block_with_metadata(x + 1, y, z, 92, m, 3);
                } else {
                    world.set_block_with_metadata(x + 1, y, z, 139, 0, 3);
                    world.set_block_with_metadata(x + 1, y, z + 1, 139, 0, 3);
                }
                let ids = [1, 5, 3, 12, 13, 4];
                for (j, &id) in ids.iter().enumerate() {
                    let e = ItemEntity::new(
                        fx + 2.2 + 0.4 * (j % 3) as f64,
                        fy + 0.5,
                        fz + 0.5 + 0.45 * (j as f64 - 2.5),
                        mc_core::item::ItemStack::new(id, 1, 0),
                    );
                    world.add_entity(Entity::Item(e));
                }
            }
            6 => {
                let m = r.next_int_bounded(8);
                world.set_block_with_metadata(x + 1, y, z, 53, m, 3);
                world.set_block_with_metadata(x + 2, y, z, 139, 0, 3);
                let m = r.next_int_bounded(6);
                world.set_block_with_metadata(x + 1, y + 1, z, 92, m, 3);
                item(world, fx + 3.5, fy + 0.5, fz + 0.5, 1);
                item(world, fx + 3.5, fy + 1.2, fz + 0.5, 2);
                let m = r.next_int_bounded(8);
                world.set_block_with_metadata(x, y, z - 1, 53, m, 3);
                let m = r.next_int_bounded(3);
                world.set_block_with_metadata(x, y, z - 2, 97, m, 3);
                world.set_block_with_metadata(x, y + 1, z - 1, 123, 0, 3);
                item(world, fx + 0.5, fy + 0.5, fz - 3.5, 3);
            }
            1 => {
                world.set_block_with_metadata(x + 2, y, z, 46, 0, 3);
            }
            2 => {
                item(world, fx + 1.5, fy + 0.5, fz + 0.5, 1);
                item(world, fx - 0.5, fy + 0.5, fz + 0.5, 2);
                item(world, fx + 0.5, fy + 0.5, fz + 2.5, 3);
            }
            3 => {
                world.set_block_with_metadata(x, y + 4, z, 12, 0, 3);
            }
            4 => {
                world.add_entity(Entity::PrimedTnt(PrimedTntEntity::new(fx + 0.5, fy, fz + 1.5)));
            }
            5 => {
                world.set_block_with_metadata(x, y, z + 3, 152, 0, 3);
                world.set_block_with_metadata(x, y, z + 4, 46, 0, 3);
            }
            _ => {}
        }
    }
    counts
}

/// The probe's TNT hash: position, velocity, fuse, onGround.
/// The probe's `thrownstate` hash: position, velocity, yaw, pitch and the entity's Random, in entity order.
fn thrown_state(world: &mc_core::world::World) -> (i32, i64) {
    let (mut n, mut h) = (0i32, 0i64);
    for id in &world.entity_order {
        let e = &world.entity_map[id];
        let (b, pitch, random) = match e {
            mc_core::entity::Entity::Thrown(t) => (&t.base, t.pitch, &t.random),
            mc_core::entity::Entity::Arrow(a) => (&a.base, a.pitch, &a.random),
            _ => continue,
        };
        if b.removed {
            continue;
        }
        n += 1;
        for v in [b.x, b.y, b.z, b.velocity_x, b.velocity_y, b.velocity_z] {
            h = h.wrapping_mul(31).wrapping_add(v.to_bits() as i64);
        }
        h = h.wrapping_mul(31).wrapping_add(b.yaw.to_bits() as i32 as i64);
        h = h.wrapping_mul(31).wrapping_add(pitch.to_bits() as i32 as i64);
        h = h.wrapping_mul(31).wrapping_add(random.internal_seed());
    }
    (n, h)
}

/// Each living entity's fields as the probe's `mobone` records print them (Debug of golden values).
fn mob_fields(world: &mc_core::world::World) -> Vec<Vec<String>> {
    use mc_golden::Value;
    let mut out = Vec::new();
    for id in &world.entity_order {
        let (e, l) = match &world.entity_map[id] {
            mc_core::entity::Entity::Bat(b) => (&b.base, &b.living),
            mc_core::entity::Entity::PathMob(c) => (&c.base, &c.living),
            _ => continue,
        };
        if e.removed {
            continue;
        }
        let mut v: Vec<Value> = [e.x, e.y, e.z, e.velocity_x, e.velocity_y, e.velocity_z].iter().map(|d| Value::D(d.to_bits())).collect();
        v.extend([e.yaw, l.pitch, l.head_yaw, l.body_yaw, l.health].iter().map(|f| Value::F(f.to_bits())));
        v.push(Value::L(l.random.internal_seed()));
        v.push(Value::Z(e.on_ground));
        out.push(v.iter().map(|x| format!("{x:?}")).collect());
    }
    out
}

/// The probe's `mobstate` hash: living entities in entity order (D74).
fn mob_state(world: &mc_core::world::World) -> (i32, i64) {
    let (mut n, mut h) = (0i32, 0i64);
    for id in &world.entity_order {
        let (e, l, roosting) = match &world.entity_map[id] {
            mc_core::entity::Entity::Bat(b) => (&b.base, &b.living, Some(b.roosting)),
            mc_core::entity::Entity::PathMob(c) => (&c.base, &c.living, None),
            _ => continue,
        };
        if e.removed {
            continue;
        }
        n += 1;
        for v in [e.x, e.y, e.z, e.velocity_x, e.velocity_y, e.velocity_z] {
            h = h.wrapping_mul(31).wrapping_add(v.to_bits() as i64);
        }
        for v in [e.yaw, l.pitch, l.head_yaw, l.body_yaw, l.health] {
            h = h.wrapping_mul(31).wrapping_add(v.to_bits() as i32 as i64);
        }
        h = h.wrapping_mul(31).wrapping_add(l.random.internal_seed());
        h = h.wrapping_mul(31).wrapping_add(e.on_ground as i64);
        if let Some(r) = roosting {
            h = h.wrapping_mul(31).wrapping_add(r as i64);
        }
    }
    (n, h)
}

/// The probe's `mobstate2`: the rest of the living entities' tick state, one hash per mob (D85). The field order is the
/// probe's `MOB2_ENTITY`, `MOB2_LIVING`, then `getBreath()`.
fn mob_state2(world: &mc_core::world::World) -> (i32, i64, Vec<i64>) {
    let (mut n, mut h) = (0i32, 0i64);
    let mut ones = Vec::new();
    for id in &world.entity_order {
        let (e, l) = match &world.entity_map[id] {
            mc_core::entity::Entity::Bat(b) => (&b.base, &b.living),
            mc_core::entity::Entity::PathMob(c) => (&c.base, &c.living),
            _ => continue,
        };
        if e.removed {
            continue;
        }
        n += 1;
        let f = |v: f32| v.to_bits() as i32 as i64;
        let d = |v: f64| v.to_bits() as i64;
        let b = |v: bool| v as i64;
        let vals: Vec<i64> = vec![
            d(l.last_x), d(l.last_y), d(l.last_z), f(l.last_yaw), f(l.last_pitch), f(e.fall_distance), f(e.walk_distance),
            f(e.distance_moved), e.on_fire_timer as i64, e.ticks as i64, b(l.in_water), b(e.colliding_horizontally),
            b(e.colliding_vertically), b(e.colliding), l.invulnerable_timer as i64,
            f(l.prev_health), l.damaged_timer as i64, l.damaged_time as i64, f(l.damaged_swing_dir), l.death_ticks as i64,
            l.attack_timer as i64, f(l.last_attack_animation_progress), f(l.attack_animation_progress),
            f(l.last_walk_animation_speed), f(l.walk_animation_speed), f(l.walk_animation_progress), f(l.last_tilt), f(l.tilt),
            f(l.last_body_yaw), f(l.last_head_yaw), b(l.dead), l.far_from_player_ticks as i64, f(l.last_walk_progress),
            f(l.walk_progress), f(l.total_walk_distance), f(l.last_total_walk_distance), f(l.last_damage_taken), b(l.jumping),
            f(l.sideways_speed), f(l.forward_speed), f(l.rotation_speed), f(l.speed), l.jumping_cooldown as i64, f(l.absorption),
            l.breath as i64,
        ];
        let one = vals.iter().fold(0i64, |a, v| a.wrapping_mul(31).wrapping_add(*v));
        ones.push(one);
        h = h.wrapping_mul(31).wrapping_add(one);
    }
    (n, h, ones)
}

fn tnt_state(world: &mc_core::world::World) -> (i32, i64) {
    let mut h: i64 = 0;
    let mut n = 0;
    for e in world.entities() {
        let mc_core::entity::Entity::PrimedTnt(t) = e else { continue };
        if t.base.removed {
            continue;
        }
        n += 1;
        let b = &t.base;
        for v in [b.x, b.y, b.z, b.velocity_x, b.velocity_y, b.velocity_z] {
            h = h.wrapping_mul(31).wrapping_add(v.to_bits() as i64);
        }
        h = h.wrapping_mul(31).wrapping_add(t.fuse as i64);
        h = h.wrapping_mul(31).wrapping_add(b.on_ground as i64);
    }
    (n, h)
}

/// The probe's falling-block hash (ServerProbe.entityState): x, y, z, velocityY bits, fallingTicks, onGround.
fn falling_state(world: &mc_core::world::World) -> (i32, i64) {
    let mut h: i64 = 0;
    let mut n = 0;
    for e in world.entities() {
        let mc_core::entity::Entity::FallingBlock(f) = e else { continue };
        if f.base.removed {
            continue;
        }
        n += 1;
        for v in [f.base.x, f.base.y, f.base.z, f.base.velocity_y] {
            h = h.wrapping_mul(31).wrapping_add(v.to_bits() as i64);
        }
        h = h.wrapping_mul(31).wrapping_add(f.falling_ticks as i64);
        h = h.wrapping_mul(31).wrapping_add(f.base.on_ground as i64);
    }
    (n, h)
}

/// The probe's item hash (ServerProbe.entityState): position, velocity, age, pickup delay, health, id, size, onGround.
fn item_state(world: &mc_core::world::World) -> (i32, i64) {
    let mut h: i64 = 0;
    let mut n = 0;
    for e in world.entities() {
        let mc_core::entity::Entity::Item(it) = e else { continue };
        if it.base.removed {
            continue;
        }
        n += 1;
        let b = &it.base;
        for v in [b.x, b.y, b.z, b.velocity_x, b.velocity_y, b.velocity_z] {
            h = h.wrapping_mul(31).wrapping_add(v.to_bits() as i64);
        }
        for v in [it.age, it.pickup_delay, it.health, it.stack.id, it.stack.size, b.on_ground as i32, b.on_fire_timer] {
            h = h.wrapping_mul(31).wrapping_add(v as i64);
        }
        h = h.wrapping_mul(31).wrapping_add(it.random.internal_seed());
    }
    (n, h)
}

/// A player in seed 3 with 600 plantings of saplings, 2x2 jungle saplings, stems and nether wart planted around it, 12000 ticks:
/// trees grow (all kinds, notifying neighbours), stems grow and place fruit, wart ripens.
#[test]
fn plants_match_oracle() {
    check_plants("worldplants.golden", 3, 12000);
}

/// The probe's `plant`: Random(77), 600 plantings within 40 blocks of spawn (see ServerProbe.plant).
fn plant(world: &mut mc_core::world::World, spawn: (i32, i32)) -> [usize; 4] {
    let r = mc_jvm::JavaRandom::new(77);
    let (sx, sz) = spawn;
    let top = |w: &mut mc_core::world::World, x: i32, z: i32| {
        let mut y = 255;
        while y > 0 && w.get_block(x, y - 1, z) == 0 {
            y -= 1;
        }
        y
    };
    let mut counts = [0usize; 4];
    for _ in 0..600 {
        let x = sx - 40 + r.next_int_bounded(81);
        let z = sz - 40 + r.next_int_bounded(81);
        let kind = r.next_int_bounded(10);
        let y = top(world, x, z);
        let below = world.get_block(x, y - 1, z);
        if kind <= 5 {
            let ty = r.next_int_bounded(4);
            let grown = r.next_boolean();
            if below == 2 || below == 3 {
                world.set_block_with_metadata(x, y, z, 6, ty | if grown { 8 } else { 0 }, 3);
                counts[0] += 1;
            }
        } else if kind <= 7 {
            let melon = r.next_boolean();
            let meta = 4 + r.next_int_bounded(4);
            let wet = r.next_boolean();
            if y > 1 {
                world.set_block_with_metadata(x, y - 1, z, 60, if wet { 7 } else { 0 }, 3);
                world.set_block_with_metadata(x, y, z, if melon { 105 } else { 104 }, meta, 3);
                counts[1] += 1;
            }
        } else if kind == 8 {
            let meta = r.next_int_bounded(4);
            if y > 1 {
                world.set_block_with_metadata(x, y - 1, z, 88, 0, 3);
                world.set_block_with_metadata(x, y, z, 115, meta, 3);
                counts[2] += 1;
            }
        } else {
            let grown = r.next_boolean();
            if y > 1 {
                for a in 0..2 {
                    for b in 0..2 {
                        if world.get_block(x + a, y, z + b) == 0 {
                            world.set_block_with_metadata(x + a, y - 1, z + b, 3, 0, 3);
                            world.set_block_with_metadata(x + a, y, z + b, 6, 3 | if grown { 8 } else { 0 }, 3);
                            counts[3] += 1;
                        }
                    }
                }
            }
        }
    }
    counts
}

/// The probe's `setups` (see ServerProbe.setups): Random(78), 200 targeted set-ups after the plantings.
fn setups(world: &mut mc_core::world::World, spawn: (i32, i32)) -> [usize; 7] {
    let r = mc_jvm::JavaRandom::new(78);
    let (sx, sz) = spawn;
    let top = |w: &mut mc_core::world::World, x: i32, z: i32| {
        let mut y = 255;
        while y > 0 && w.get_block(x, y - 1, z) == 0 {
            y -= 1;
        }
        y
    };
    let soils = [60, 3, 2, 12];
    let plant_ids = [31, 37, 38, 6];
    let plant_meta = [1, 0, 0, 0];
    let mut counts = [0usize; 7];
    for _ in 0..200 {
        let x = sx - 40 + r.next_int_bounded(81);
        let z = sz - 40 + r.next_int_bounded(81);
        let kind = r.next_int_bounded(7);
        let y = top(world, x, z);
        if !(2..=250).contains(&y) {
            continue;
        }
        counts[kind as usize] += 1;
        let set = |w: &mut mc_core::world::World, x: i32, y: i32, z: i32, id: i32, m: i32| {
            w.set_block_with_metadata(x, y, z, id, m, 3);
        };
        match kind {
            0 => {
                let stem = if r.next_boolean() { 105 } else { 104 };
                let pattern = r.next_int_bounded(4);
                for a in -1..=1 {
                    for b in -1..=1 {
                        let wet = r.next_boolean();
                        set(world, x + a, y, z + b, 0, 0);
                        set(world, x + a, y - 1, z + b, 60, if wet { 7 } else { 0 });
                    }
                }
                set(world, x, y, z, stem, 7);
                if pattern == 0 || pattern == 2 {
                    set(world, x + 1, y, z, stem, 7);
                }
                if pattern == 1 || pattern == 2 {
                    set(world, x, y, z + 1, stem, 7);
                }
                if pattern == 3 {
                    set(world, x + 1, y, z - 1, stem, 7);
                }
            }
            1 => {
                let stem = if r.next_boolean() { 105 } else { 104 };
                for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                    let soil = soils[r.next_int_bounded(4) as usize];
                    set(world, x + dx, y, z + dz, 0, 0);
                    set(world, x + dx, y - 1, z + dz, soil, 0);
                }
                set(world, x, y - 1, z, 60, 7);
                set(world, x, y, z, stem, 7);
            }
            2 => {
                let stem = if r.next_boolean() { 105 } else { 104 };
                let meta = r.next_int_bounded(8);
                set(world, x, y - 1, z, 3, 0);
                set(world, x, y, z, stem, meta);
            }
            3 => {
                let meta = r.next_int_bounded(4);
                set(world, x, y - 1, z, 3, 0);
                set(world, x, y, z, 115, meta);
            }
            4 => {
                let ty = r.next_int_bounded(4);
                let grown = r.next_boolean();
                set(world, x, y - 1, z, 12, 0);
                set(world, x, y, z, 6, ty | if grown { 8 } else { 0 });
            }
            5 => {
                let corner = r.next_boolean();
                for a in 0..3 {
                    for b in 0..3 {
                        set(world, x + a, y, z + b, 0, 0);
                        set(world, x + a, y - 1, z + b, 3, 0);
                        if corner && a == 2 && b == 2 {
                            continue;
                        }
                        let flagged = !corner || (a == 1 && b == 1);
                        set(world, x + a, y, z + b, 6, 3 | if flagged { 8 } else { 0 });
                    }
                }
            }
            _ => {
                for a in -1..=1 {
                    for b in -1..=1 {
                        let p = if a == 0 && b == 0 { -1 } else { r.next_int_bounded(4) };
                        set(world, x + a, y, z + b, 0, 0);
                        set(world, x + a, y - 1, z + b, 2, 0);
                        if p >= 0 {
                            set(world, x + a, y, z + b, plant_ids[p as usize], plant_meta[p as usize]);
                        }
                    }
                }
                set(world, x, y, z, 6, 1 | 8);
            }
        }
    }
    counts
}

fn check_plants(file: &str, seed: i64, n: usize) {
    check_impl(file, seed, n, false, true, true, "")
}

/// The player in seed 3 from time of day 13000 (night) for 6000 ticks: darkness, grass dying in the dark.
#[test]
fn night_matches_oracle() {
    check_impl("worldnight.golden", 3, 6000, false, true, false, "night");
}

/// The player in seed 24 (jungle, snow) with the plantings, in rain for 6000 ticks (no thunder): snow layers,
/// farmland kept wet by rain, the rain gradient.
#[test]
fn rain_matches_oracle() {
    check_impl("worldrain.golden", 24, 6000, false, true, true, "rain");
}

fn check(file: &str, seed: i64, n: usize) {
    check_with(file, seed, n, false)
}

fn check_with(file: &str, seed: i64, n: usize, fire: bool) {
    check_full(file, seed, n, fire, false)
}

/// World.randomTickLCG and the cave-sound cooldown in the player suites (as the probe).
const TICK_LCG: i32 = 0x5DEECE6;
const TICK_SOUND_COOLDOWN: i32 = 300;

fn check_full(file: &str, seed: i64, n: usize, fire: bool, player: bool) {
    check_impl(file, seed, n, fire, player, false, "")
}

fn check_impl(file: &str, seed: i64, n: usize, fire: bool, player: bool, plants: bool, variant: &str) {
    let records = load(file);
    let started = mc_core::server::start_with(seed, WorldGeneratorType::Default, true);
    let mut world = started.world;
    // World.random keeps its state from generation (D47), as in the probe: check it before the first tick
    let generated = records.iter().find(|r| r.op == "worldrandom").expect("worldrandom record").v(0).l();
    assert_eq!(world.random.internal_seed(), generated, "{file}: World.random after generation");
    let mut lit = 0;
    let mut planted = None;
    // as the probe: the LCG (unseeded in vanilla) gets a known value in every suite
    world.random_tick_lcg = TICK_LCG;
    if player {
        // the player suites' server.properties: spawn-animals (and spawn-monsters) false - the spawner does nothing
        world.spawn_animals = false;
        world.ambient_sound_cooldown = TICK_SOUND_COOLDOWN;
        let (sx, sz) = (started.spawn.0, started.spawn.2);
        let mut sy = 255;
        while sy > 0 && world.get_block(sx, sy - 1, sz) == 0 {
            sy -= 1;
        }
        world.players.push((sx as f64 + 0.5, sy as f64, sz as f64 + 0.5));
        if plants {
            planted = Some(plant(&mut world, (sx, sz)));
            let s = setups(&mut world, (sx, sz));
            eprintln!("ticks ({file}): targeted set-ups by kind {s:?}");
            assert!(s.iter().all(|&c| c > 0));
        }
    }
    if fire {
        // as the probe: Random(99), 60 columns within 48 blocks of spawn, fire in the first air above the top
        let r = mc_jvm::JavaRandom::new(99);
        let (sx, sz) = (started.spawn.0, started.spawn.2);
        for _ in 0..60 {
            let x = sx - 48 + r.next_int_bounded(96);
            let z = sz - 48 + r.next_int_bounded(96);
            let mut y = 255;
            while y > 0 && world.get_block(x, y - 1, z) == 0 {
                y -= 1;
            }
            if world.get_block(x, y, z) == 0 {
                world.set_block_with_metadata(x, y, z, 51, 0, 3);
                lit += 1;
            }
        }
    }
    let mut timed_actions = Vec::new();
    world.init_weather_and_darkness();
    if matches!(variant, "rails" | "pistons" | "firetnt") {
        // as the probe: the world runs until fewer than 300 scheduled ticks (left by generation) are pending, so what the
        // set-ups schedule is not stuck behind the backlog
        let warm = records.iter().find(|r| r.op == "circwarm").expect("circwarm").v(0).i();
        let ws: Vec<_> = records.iter().filter(|r| r.op == "warmstate").collect();
        assert_eq!(ws.len() as i32, warm);
        let wo: Vec<_> = records.iter().filter(|r| r.op == "warmorder").collect();
        for (i, r) in ws.iter().enumerate() {
            if player {
                let o = wo[i];
                let order: Vec<(i32, i32, i32)> =
                    (0..(o.tokens.len() - 1) / 3).map(|j| (o.v(1 + 3 * j).i(), o.v(2 + 3 * j).i(), o.v(3 + 3 * j).i())).collect();
                world.identity_override = Some(order.iter().map(|&(x, z, id)| ((x, z), id)).collect());
            }
            world.tick_server();
            assert_eq!(world.random.internal_seed(), r.v(1).l(), "warm-up tick {}: World.random", i + 1);
            assert_eq!(world.random_tick_lcg, r.v(2).i(), "warm-up tick {}: randomTickLCG", i + 1);
            assert_eq!(world.scheduled_ticks().count() as i32, r.v(3).i(), "warm-up tick {}: pending ticks", i + 1);
        }
        eprintln!("ticks ({file}): {warm} warm-up ticks identical");
    }
    if variant == "rails" {
        let (s, actions) = rail_setups(&mut world, (started.spawn.0, started.spawn.2));
        eprintln!("ticks ({file}): rail lines by power kind {s:?}, {} power changes", actions.len());
        assert!(s.iter().all(|&c| c > 0));
        timed_actions = actions;
    }
    // as the probe: after the world's construction (the rain gradient stays 0, the darkness is the old one)
    match variant {
        "night" => world.day_time = 13000,
        "rain" => {
            world.weather.raining = true;
            world.weather.rain_time = 20000;
            world.weather.thundering = false;
            world.weather.thunder_time = 20000;
        }
        "thunder" => {
            world.weather.raining = true;
            world.weather.rain_time = 20000;
            world.weather.thundering = true;
            world.weather.thunder_time = 20000;
        }
        _ => {}
    }
    let states: Vec<_> = records.iter().filter(|r| r.op == "tickstate").collect();
    let fire_tnt = variant == "firetnt";
    let tnt = variant == "tnt" || fire_tnt;
    let pistons = variant == "pistons";
    let furnaces = variant == "furnaces";
    let hoppers = variant == "hoppers";
    let dispensers = variant == "dispensers";
    let bats = variant == "bats";
    let chickens = matches!(variant, "chickens" | "animals" | "zombies" | "monsters" | "spiders" | "hazards" | "squids");
    let redstone = variant == "redstone";
    let mobs = bats || chickens || redstone;
    let circuits = variant == "circuits" || furnaces || hoppers || dispensers || mobs;
    let entities = variant == "entities" || tnt || pistons || furnaces || hoppers || dispensers || mobs;
    // the animals: (tick, x, y, z, kind), spawned at (x + 0.5, y, z + 0.5) (D75, D76)
    let chicken_spawns: Vec<[i32; 5]> = records
        .iter()
        .filter(|r| r.op == "circchicken")
        .map(|r| [r.v(0).i(), r.v(1).i(), r.v(2).i(), r.v(3).i(), if r.tokens.len() > 4 { r.v(4).i() } else { 0 }])
        .collect();
    let spawn_chicken = |w: &mut mc_core::world::World, c: &[i32; 5]| {
        use mc_core::entity::MobKind as K;
        let kind = [K::Chicken, K::Pig, K::Cow, K::Sheep, K::Zombie, K::Skeleton, K::Creeper, K::Spider, K::Squid][c[4] as usize];
        let e = w.new_animal(kind, c[1] as f64 + 0.5, c[2] as f64, c[3] as f64 + 0.5);
        w.add_entity(mc_core::entity::Entity::PathMob(Box::new(e)));
    };
    // item entities of the hopper areas: (tick, x, y, z, item, count), dropped at (x + 0.5, y + 1.25, z + 0.5)
    let circuit_entities: Vec<[i32; 6]> = records
        .iter()
        .filter(|r| r.op == "circentity")
        .map(|r| [r.v(0).i(), r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i()])
        .collect();
    let drop_item = |w: &mut mc_core::world::World, a: &[i32; 6]| {
        let e = mc_core::entity::ItemEntity::new(
            a[1] as f64 + 0.5,
            a[2] as f64 + 1.25,
            a[3] as f64 + 0.5,
            mc_core::item::ItemStack::new(a[4], a[5], 0),
        );
        w.add_entity(mc_core::entity::Entity::Item(e));
    };
    let mut circuit_areas: Vec<(i32, i32)> = Vec::new();
    let mut circuit_uses: Vec<[i32; 4]> = Vec::new();
    let mut circuit_acts: Vec<[i32; 6]> = Vec::new();
    let mut circuit_items: Vec<[i32; 8]> = Vec::new();
    if circuits {
        let warm = records.iter().find(|r| r.op == "circwarm").expect("circwarm").v(0).i();
        for _ in 0..warm {
            world.tick_server();
        }
        // the recorded set-ups, in order (the platform and the cells), then the timed changes and per-tick hashes
        for r in &records {
            match r.op.as_str() {
                "circarea" => circuit_areas.push((r.v(0).i(), r.v(1).i())),
                "circset" => {
                    world.set_block_with_metadata(r.v(0).i(), r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), 3);
                }
                "circitem" => {
                    let (x, y, z, slot, id, count) = (r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i(), r.v(6).i());
                    let meta = if r.tokens.len() > 7 { r.v(7).i() } else { 0 };
                    if r.v(0).i() == 0 {
                        set_container_item(&mut world, x, y, z, slot, id, count, meta);
                    } else {
                        circuit_items.push([r.v(0).i(), x, y, z, slot, id, count, meta]);
                    }
                }
                "circitemrandom" => world.item_random = Some(mc_jvm::JavaRandom::new(r.v(0).l())),
                "circmeta" => {
                    world.set_block_metadata(r.v(0).i(), r.v(1).i(), r.v(2).i(), r.v(3).i(), 2);
                }
                "circpin" => {
                    use mc_core::block_entity::BlockEntity as B;
                    match world.get_block_entity(r.v(0).i(), r.v(1).i(), r.v(2).i()) {
                        Some(B::Dispenser(d)) | Some(B::Dropper(d)) => d.random = Some(mc_jvm::JavaRandom::new(r.v(3).l())),
                        other => panic!("circpin on {other:?}"),
                    }
                }
                "circact" => circuit_acts.push([r.v(0).i(), r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i()]),
                "circuse" => circuit_uses.push([r.v(0).i(), r.v(1).i(), r.v(2).i(), r.v(3).i()]),
                _ => {}
            }
        }
        assert_eq!(circuit_areas.len(), if redstone { 96 } else if mobs { 0 } else if dispensers { 64 } else if furnaces || hoppers { 40 } else { 108 });
    }
    let circuit_hashes: Vec<_> = records.iter().filter(|r| r.op == "circhash").collect();
    let (mut circuit_changes, mut circuit_last, mut circuit_last_tick) = (0, 0i64, 0usize);
    let tnt_states: Vec<_> = records.iter().filter(|r| r.op == "tntstate").collect();
    let mut max_tnt = 0;
    let mut max_thrown = 0;
    let mut math_checked = 0;
    let (mut max_mobs, mut mob_ticks, mut hurt_bats) = (0, 0, 0);
    let mut max_arrows = 0;
    let mut lightning = 0;
    let ent_states: Vec<_> = records.iter().filter(|r| r.op == "entstate").collect();
    let item_states: Vec<_> = records.iter().filter(|r| r.op == "itemstate").collect();
    let mut ent_items = std::collections::BTreeMap::<i32, Vec<(i32, i32, i32)>>::new();
    for r in records.iter().filter(|r| r.op == "entitem") {
        ent_items.entry(r.v(0).i()).or_default().push((r.v(1).i(), r.v(2).i(), r.v(3).i()));
    }
    if entities {
        // as the probe: every entity from generation removed before anything else
        world.entity_order.clear();
        world.entity_map.clear();
        world.entity_sections.clear();
        world.item_spawns.clear();
        world.item_serial = 0;
        world.tnt_serial = 0;
        world.entity_randoms = 0; // the probe resets the oracle Random's counter here (D69)
        world.math_random = mc_jvm::JavaRandom::new(4242); // and reseeds Math.random()'s (D73)
    }
    let (mut max_falling, mut items_total, mut max_items) = (0, 0, 0);
    let mut max_moving = 0;
    let piston_states: Vec<_> = records.iter().filter(|r| r.op == "pistonstate").collect();
    if pistons {
        let (s, actions) = piston_setups(&mut world, (started.spawn.0, started.spawn.2));
        eprintln!("ticks ({file}): piston machines by kind {s:?}, {} power changes", actions.len());
        assert!(s.iter().all(|&c| c > 0));
        timed_actions = actions;
    } else if fire_tnt {
        let s = fire_tnt_setups(&mut world, (started.spawn.0, started.spawn.2));
        eprintln!("ticks ({file}): fire / TNT sites by kind {s:?}");
        assert!(s.iter().all(|&c| c > 0));
    } else if furnaces || hoppers || dispensers || mobs {
        // the recorded set-ups were replayed above; the hoppers' item entities now
        for a in circuit_entities.iter().filter(|a| a[0] == 0) {
            drop_item(&mut world, a);
        }
        for c in chicken_spawns.iter().filter(|c| c[0] == 0) {
            spawn_chicken(&mut world, c);
        }
        // the bats (D74)
        for r in records.iter().filter(|r| r.op == "circbat") {
            let b = world.new_bat(r.v(0).i() as f64 + 0.5, r.v(1).i() as f64 + 0.1, r.v(2).i() as f64 + 0.5);
            world.add_entity(mc_core::entity::Entity::Bat(b));
        }
        // the dispensers' targets: primed TNT with a long fuse (D72)
        for r in records.iter().filter(|r| r.op == "circtnt") {
            let mut t = mc_core::entity::PrimedTntEntity::new(r.v(0).i() as f64 + 0.5, r.v(1).i() as f64, r.v(2).i() as f64 + 0.5);
            t.fuse = r.v(3).i();
            world.add_entity(mc_core::entity::Entity::PrimedTnt(t));
        }
    } else if tnt {
        let s = tnt_setups(&mut world, (started.spawn.0, started.spawn.2));
        eprintln!("ticks ({file}): TNT sites by kind {s:?}");
        assert!(s[1..].iter().all(|&c| c > 0), "every kind but the plain one is covered");
    } else if entities {
        let s = fall_setups(&mut world, (started.spawn.0, started.spawn.2));
        eprintln!("ticks ({file}): falling-block targets by kind {s:?}");
        assert!(s.iter().all(|&c| c > 0));
        let s = item_setups(&mut world, (started.spawn.0, started.spawn.2));
        eprintln!("ticks ({file}): item targets by kind {s:?}");
        assert!(s.iter().all(|&c| c > 0));
    }
    let orders: Vec<_> = records.iter().filter(|r| r.op == "tickorder").collect();
    assert_eq!(states.len(), n);
    let mut darkness = std::collections::BTreeSet::new();
    let mut max_pending = 0;
    for (k, r) in states.iter().enumerate() {
        let order: Vec<(i32, i32, i32)> = if player {
            let o = orders[k];
            (0..(o.tokens.len() - 1) / 3).map(|j| (o.v(1 + 3 * j).i(), o.v(2 + 3 * j).i(), o.v(3 + 3 * j).i())).collect()
        } else {
            Vec::new()
        };
        if player {
            world.identity_override = Some(order.iter().map(|&(x, z, id)| ((x, z), id)).collect());
        }
        for a in timed_actions.iter().filter(|a| a[0] == k as i32 + 1) {
            world.set_block_with_metadata(a[1], a[2], a[3], a[4], 0, 3);
        }
        if circuits {
            for a in circuit_acts.iter().filter(|a| a[0] == k as i32 + 1) {
                world.set_block_with_metadata(a[1], a[2], a[3], a[4], a[5], 3);
            }
            for a in circuit_items.iter().filter(|a| a[0] == k as i32 + 1) {
                set_container_item(&mut world, a[1], a[2], a[3], a[4], a[5], a[6], a[7]);
            }
            for a in circuit_entities.iter().filter(|a| a[0] == k as i32 + 1) {
                drop_item(&mut world, a);
            }
            for c in chicken_spawns.iter().filter(|c| c[0] == k as i32 + 1) {
                spawn_chicken(&mut world, c);
            }
            for a in circuit_uses.iter().filter(|a| a[0] == k as i32 + 1) {
                world.use_block(a[1], a[2], a[3]);
            }
        }
        world.tick_server();
        if circuits {
            let h = circuit_hash(&mut world, &circuit_areas);
            if h != circuit_hashes[k].v(1).l() {
                // locate the first differing area with the per-area hashes of this tick
                for r in records.iter().filter(|r| r.op == "circareahash" && r.v(0).i() == k as i32 + 1) {
                    let a = (r.v(1).i(), r.v(2).i());
                    let ha = circuit_hash(&mut world, &[a]);
                    if ha != r.v(3).l() {
                        let mut dump = String::new();
                        for x in a.0 - 1..=a.0 + 8 {
                            for z in a.1 - 1..=a.1 + 8 {
                                for y in 199..=202 {
                                    let id = world.get_block(x, y, z);
                                    if id != 0 && id != 1 {
                                        dump.push_str(&format!(" ({x},{y},{z}):{id}/{}", world.get_block_metadata(x, y, z)));
                                    }
                                }
                            }
                        }
                        // vanilla's last dump of the area (recorded whenever its hash changed)
                        let mut want = String::new();
                        if let Some(d) = records.iter().rfind(|d| d.op == "circareadump" && d.v(0).i() <= k as i32 + 1 && (d.v(1).i(), d.v(2).i()) == a) {
                            want = format!(" (as of tick {})", d.v(0).i());
                            let n = (d.tokens.len() - 3) / 6;
                            for j in 0..n {
                                let (x, y, z, id, m, extra) = (d.v(3 + 6 * j).i(), d.v(4 + 6 * j).i(), d.v(5 + 6 * j).i(), d.v(6 + 6 * j).i(), d.v(7 + 6 * j).i(), d.v(8 + 6 * j).i());
                                let ours = (world.get_block(x, y, z), world.get_block_metadata(x, y, z));
                                let mark = if ours == (id, m) { "" } else { " <-- port has {}/{}" };
                                want.push_str(&format!(" ({x},{y},{z}):{id}/{m}{}{}", if extra >= 0 { format!("[{extra}]") } else { String::new() }, mark.replace("{}/{}", &format!("{}/{}", ours.0, ours.1))));
                            }
                        }
                        panic!("tick {}: area {a:?} differs; port blocks:{dump}
 vanilla:{want}", k + 1);
                    }
                }
            }
            assert_eq!(h, circuit_hashes[k].v(1).l(), "tick {}: the circuit areas' blocks and metadata", k + 1);
            if h != circuit_last {
                circuit_changes += 1;
                circuit_last = h;
                circuit_last_tick = k + 1;
            }
        }
        if !entities {
            let t = r.v(0).i();
            let want: Vec<(i32, i32, i32)> =
                records.iter().filter(|g| g.op == "lightning" && g.v(0).i() == t).map(|g| (g.v(1).i(), g.v(2).i(), g.v(3).i())).collect();
            let ours = std::mem::take(&mut world.lightning_strikes);
            lightning += ours.len();
            assert_eq!(ours, want, "tick {t}: lightning bolts (position)");
        }
        if entities {
            world.tick_entities();
            if let Some(r) = records.iter().find(|r| r.op == "entrandoms" && r.v(0).i() == k as i32 + 1) {
                assert_eq!(world.entity_randoms, r.v(1).l(), "tick {}: entities constructed (D69)", k + 1);
            }
            if let Some(r) = records.iter().find(|r| r.op == "mobstate" && r.v(0).i() == k as i32 + 1) {
                let (n, h) = mob_state(&world);
                if (n, h) != (r.v(1).i(), r.v(2).l()) {
                    // the first differing mob and field, from the per-mob records
                    let ours = mob_fields(&world);
                    for g in records.iter().filter(|g| g.op == "mobone" && g.v(0).i() == k as i32 + 1) {
                        let i = g.v(1).i() as usize;
                        let want: Vec<String> = (2..15).map(|j| format!("{:?}", g.v(j))).collect();
                        let have: Vec<String> = ours.get(i).cloned().unwrap_or_default();
                        if want != have {
                            let living: Vec<_> = world.entity_order.iter().filter(|id| matches!(&world.entity_map[*id], mc_core::entity::Entity::Bat(b) if !b.base.removed) || matches!(&world.entity_map[*id], mc_core::entity::Entity::PathMob(a) if !a.base.removed)).collect();
                            eprintln!("{:#?}", world.entity_map[living[i]]);
                            panic!("tick {}: mob {i} differs
 want {want:?}
 have {have:?}", k + 1);
                        }
                    }
                }
                assert_eq!((n, h), (r.v(1).i(), r.v(2).l()), "tick {}: living entities (count, hash)", k + 1);
                if let Some(r2) = records.iter().find(|r| r.op == "mobstate2" && r.v(0).i() == k as i32 + 1) {
                    let (n2, h2, ones) = mob_state2(&world);
                    if (n2, h2) != (r2.v(1).i(), r2.v(2).l()) {
                        for g in records.iter().filter(|g| g.op == "mobtwo" && g.v(0).i() == k as i32 + 1) {
                            let i = g.v(1).i() as usize;
                            assert_eq!(ones.get(i).copied(), Some(g.v(2).l()), "tick {}: mob {i}'s animation / timer state differs", k + 1);
                        }
                    }
                    assert_eq!((n2, h2), (r2.v(1).i(), r2.v(2).l()), "tick {}: living entities (animation, timers, fall / fire; count, hash)", k + 1);
                }
                max_mobs = max_mobs.max(n);
                mob_ticks += 1;
                hurt_bats = hurt_bats.max(
                    world.entity_map.values().filter(|e| matches!(e, mc_core::entity::Entity::Bat(b) if b.living.health < b.living.max_health)).count(),
                );
            }
            if let Some(r) = records.iter().find(|r| r.op == "mathrandom" && r.v(0).i() == k as i32 + 1) {
                assert_eq!(world.math_random.internal_seed(), r.v(1).l(), "tick {}: Math.random() draws (D73)", k + 1);
                math_checked += 1;
            }
            if let Some(r) = records.iter().find(|r| r.op == "thrownstate" && r.v(0).i() == k as i32 + 1) {
                let (n, h) = thrown_state(&world);
                assert_eq!((n, h), (r.v(1).i(), r.v(2).l()), "tick {}: thrown entities (count, hash)", k + 1);
                max_thrown = max_thrown.max(n);
                let arrows = world.entity_map.values().filter(|e| matches!(e, mc_core::entity::Entity::Arrow(a) if !a.base.removed)).count();
                max_arrows = max_arrows.max(arrows);
            }
            let t = r.v(0).i();
            let (n, h) = falling_state(&world);
            let g = ent_states[k];
            assert_eq!((n, h), (g.v(1).i(), g.v(2).l()), "tick {t}: falling blocks (count, hash of position / velocity / ticks / ground)");
            max_falling = max_falling.max(n);
            let ours: Vec<(i32, i32, i32)> = std::mem::take(&mut world.item_spawns);
            let want = ent_items.remove(&t).unwrap_or_default();
            items_total += want.len();
            assert_eq!(ours, want, "tick {t}: item entities added (item, damage, count), in order");
            let (n, h) = item_state(&world);
            let g = item_states[k];
            assert_eq!((n, h), (g.v(1).i(), g.v(2).l()), "tick {t}: item entities (count, hash of position / velocity / age / delay / health / stack / ground)");
            max_items = max_items.max(n);
            if pistons {
                let (n, h) = piston_state(&world);
                let g = piston_states[k];
                assert_eq!((n, h), (g.v(1).i(), g.v(2).l()), "tick {t}: moving block entities (count, hash of state)");
                max_moving = max_moving.max(n);
            }
            if !piston_states.is_empty() && !pistons {
                let (n, h) = piston_state(&world);
                let g = piston_states[k];
                assert_eq!((n, h), (g.v(1).i(), g.v(2).l()), "tick {t}: moving block entities (count, hash of state)");
                max_moving = max_moving.max(n);
            }
            if !tnt_states.is_empty() {
                let (n, h) = tnt_state(&world);
                let g = tnt_states[k];
                assert_eq!((n, h), (g.v(1).i(), g.v(2).l()), "tick {t}: primed TNT (count, hash of position / velocity / fuse / ground)");
                max_tnt = max_tnt.max(n);
            }
            if t == 1190 && !tnt && !pistons && !furnaces && !hoppers && !dispensers && !mobs {
                late_sand(&mut world, (started.spawn.0, started.spawn.2));
            }
        }
        if player {
            let want: Vec<(i32, i32)> = order.iter().map(|&(x, z, _)| (x, z)).collect();
            assert_eq!(world.ticking_chunk_order(), want, "tick {}: ticking-chunk iteration order", r.v(0).i());
        }
        let w = &world.weather;
        let pending = world.scheduled_ticks().count();
        max_pending = max_pending.max(pending);
        let ours = (
            world.time,
            world.random.internal_seed(),
            w.rain_time,
            w.thunder_time,
            w.raining,
            w.thundering,
            world.ambient_darkness,
            pending as i32,
        );
        let gold = (
            r.v(1).l(),
            r.v(2).l(),
            r.v(3).i(),
            r.v(4).i(),
            r.v(5).z(),
            r.v(6).z(),
            r.v(7).i(),
            r.v(8).i(),
        );
        darkness.insert(world.ambient_darkness);
        if ours.7 != gold.7 {
            if let Some(pl) = records.iter().find(|p| p.op == "pendinglist" && p.v(0).i() == r.v(0).i()) {
                let n = (pl.tokens.len() - 1) / 5;
                let want: Vec<(i32, i32, i32, i32, i64)> = (0..n).map(|j| (pl.v(1 + 5 * j).i(), pl.v(2 + 5 * j).i(), pl.v(3 + 5 * j).i(), pl.v(4 + 5 * j).i(), pl.v(5 + 5 * j).l())).collect();
                let have: Vec<(i32, i32, i32, i32, i64)> = world.scheduled_ticks().map(|t| (t.x, t.y, t.z, t.block, t.time)).collect();
                let extra: Vec<_> = have.iter().filter(|t| !want.contains(t)).collect();
                let missing: Vec<_> = want.iter().filter(|t| !have.contains(t)).collect();
                panic!("tick {}: pending ticks differ: port has extra {extra:?}, is missing {missing:?}", r.v(0).i());
            }
        }
        assert_eq!(world.random_tick_lcg, r.v(9).i(), "tick {}: randomTickLCG", r.v(0).i());
        assert_eq!(ours, gold, "tick {}: (time, World.random, rain, thunder, raining, thundering, darkness, pending)", r.v(0).i());
    }
    let ticks: Vec<_> = world.scheduled_ticks().copied().collect();
    if fire {
        let fires: usize = (-12..=12)
            .flat_map(|dx| (-12..=12).map(move |dz| (dx, dz)))
            .filter_map(|(dx, dz)| world.chunk((started.spawn.0 >> 4) + dx, (started.spawn.2 >> 4) + dz))
            .map(|c| c.sections.iter().flatten().map(|s| s.blocks.iter().filter(|&&b| b == 51).count()).sum::<usize>())
            .sum();
        eprintln!("ticks ({file}): {lit} fires lit, {fires} burning at the end");
        assert!(lit > 0);
    }
    if let Some(p) = planted {
        // what the plantings became: grown trees (saplings gone), fruit, ripe wart, in the chunks around spawn
        let (cx, cz) = (started.spawn.0 >> 4, started.spawn.2 >> 4);
        let mut count = std::collections::BTreeMap::<i32, usize>::new();
        for dx in -4..=4 {
            for dz in -4..=4 {
                if let Some(c) = world.chunk(cx + dx, cz + dz) {
                    for s in c.sections.iter().flatten() {
                        for &b in s.blocks.iter() {
                            if [6, 86, 103, 104, 105, 115].contains(&b) {
                                *count.entry(b as i32).or_default() += 1;
                            }
                        }
                    }
                }
            }
        }
        eprintln!("ticks ({file}): planted saplings {} stems {} wart {} jungle 2x2 saplings {}; blocks of those kinds at the end: {count:?}", p[0], p[1], p[2], p[3]);
        assert!(p.iter().all(|&c| c > 0));
    }
    if variant == "thunder" {
        eprintln!("ticks ({file}): {lightning} lightning bolts identical");
        assert!(lightning > 0);
    }
    if pistons {
        eprintln!("ticks ({file}): moving block entities identical every tick (up to {max_moving} at once)");
        assert!(max_moving > 0);
    }
    if entities {
        eprintln!("ticks ({file}): falling blocks identical every tick (up to {max_falling} at once), {items_total} item entities added, up to {max_items} at once, primed TNT up to {max_tnt} at once, identical every tick");
        assert!(furnaces || hoppers || dispensers || mobs || (max_falling > 0 && items_total > 0));
        if chickens {
            eprintln!(
                "ticks ({file}): animals identical on {mob_ticks} ticks (up to {max_mobs}); Math.random() on {math_checked} ticks; {} grass eaten",
                world.grass_eaten
            );
            assert!(mob_ticks > 0 && max_mobs > 0 && math_checked > 0);
        }
        if bats {
            let roosting = world
                .entity_map
                .values()
                .filter(|e| matches!(e, mc_core::entity::Entity::Bat(b) if b.roosting))
                .count();
            eprintln!(
                "ticks ({file}): bats identical on {mob_ticks} ticks (up to {max_mobs}; {roosting} roosting at the end, up to {hurt_bats} hurt at once, {} left); Math.random() on {math_checked} ticks",
                world.entity_map.len()
            );
            assert!(mob_ticks > 0 && max_mobs > 0 && math_checked > 0);
        }
        if dispensers {
            eprintln!(
                "ticks ({file}): snowballs and arrows identical every tick (up to {max_thrown} at once, {max_arrows} arrows); {} entity hits",
                world.projectile_entity_hits
            );
            assert!(max_thrown > 0 && max_arrows > 0 && world.projectile_entity_hits > 0);
            eprintln!("ticks ({file}): Math.random() identical on {math_checked} ticks");
            assert!(math_checked > 0);
        }
    }
    if circuits && (!mobs || redstone) {
        eprintln!("ticks ({file}): the circuit areas changed on {circuit_changes} of {n} ticks, last at tick {circuit_last_tick}; {} torch burn-outs", world.torch_burnouts);
        if !furnaces && !hoppers && !dispensers && !redstone {
            assert!(world.torch_burnouts > 0, "the torch loops should burn out at least once");
        }
        assert!(circuit_changes >= 50);
    }
    let golden: Vec<_> = records.iter().filter(|r| r.op == "worldchunk").collect();
    let mut bad = Vec::new();
    for r in &golden {
        let (cx, cz) = (r.v(0).i(), r.v(1).i());
        let root = nbt::read(r.bytes(2)).expect("chunk nbt").compound;
        let time = root.get_compound("Level").unwrap().get_long("LastUpdate").unwrap();
        let ours = world.chunk(cx, cz).expect("chunk").write_nbt(time, true, &ticks);
        let mut ours_root = NbtCompound::new();
        ours_root.put("Level", Nbt::Compound(ours));
        if nbt::write_ref(&JString::from(""), &ours_root).unwrap() != r.bytes(2) {
            bad.push((cx, cz));
        }
    }
    assert!(bad.is_empty(), "{} of {} chunks differ after the ticks, e.g. {:?}", bad.len(), golden.len(), &bad[..bad.len().min(10)]);
    eprintln!(
        "ticks ({file}): {n} server ticks identical (time, World.random, weather, darkness {darkness:?}, pending ticks: up to {max_pending}); {} saved chunks identical; {} falling-block entities spawned",
        golden.len(),
        world.spawned_falling_blocks.len()
    );
}
