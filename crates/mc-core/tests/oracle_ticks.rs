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

fn check(file: &str, seed: i64, n: usize) {
    let records = load(file);
    let mut world = mc_core::server::start_with(seed, WorldGeneratorType::Default, true).world;
    world.random.set_seed(TICK_RANDOM_SEED);
    world.init_weather_and_darkness();
    let states: Vec<_> = records.iter().filter(|r| r.op == "tickstate").collect();
    assert_eq!(states.len(), n);
    let mut darkness = std::collections::BTreeSet::new();
    let mut max_pending = 0;
    for r in &states {
        world.tick_server();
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
        assert_eq!(ours, gold, "tick {}: (time, World.random, rain, thunder, raining, thundering, darkness, pending)", r.v(0).i());
    }
    let ticks: Vec<_> = world.scheduled_ticks().copied().collect();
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
