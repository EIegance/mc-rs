//! The server tick loop without players (D42) against the original: seed 42 with structures, World.random set to
//! a known seed (its state after generation depends on entities, not ported), then 400 x `ServerWorld.tick()`
//! (worldticks.golden, ServerProbe ticks mode). After every tick: time, World.random's state, weather, ambient
//! darkness and the number of pending scheduled ticks; at the end every saved chunk byte for byte (entities masked).

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::nbt::{self, Nbt, NbtCompound};
use mc_golden::load;
use mc_jvm::JString;

const TICK_RANDOM_SEED: i64 = 20131019;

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
    let records = load(file);
    let started = mc_core::server::start_with(seed, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.random.set_seed(TICK_RANDOM_SEED);
    let mut lit = 0;
    if player {
        world.random_tick_lcg = TICK_LCG;
        world.ambient_sound_cooldown = TICK_SOUND_COOLDOWN;
        let (sx, sz) = (started.spawn.0, started.spawn.2);
        let mut sy = 255;
        while sy > 0 && world.get_block(sx, sy - 1, sz) == 0 {
            sy -= 1;
        }
        world.players.push((sx as f64 + 0.5, sy as f64, sz as f64 + 0.5));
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
    world.init_weather_and_darkness();
    let states: Vec<_> = records.iter().filter(|r| r.op == "tickstate").collect();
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
        world.tick_server();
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
        if player {
            assert_eq!(world.random_tick_lcg, r.v(9).i(), "tick {}: randomTickLCG", r.v(0).i());
        }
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
