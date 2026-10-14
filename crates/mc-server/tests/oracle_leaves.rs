//! Differential test: a fresh world with a player standing at spawn, 600 server ticks (ServerWorld.tick with the
//! player's random ticks around it, no entity ticks). Leaves without a log in reach decay (LeavesBlock.tick) and drop
//! their apples and saplings as item entities where they were; the item entities (count and state, every tick, and the
//! list at tick 0 and at the end), Math.random()'s state, the tick state and every saved chunk match the original's
//! (oracle/golden/worldleaves.golden, worldleaves3.golden: ServerProbe "ticks 600 player leaves", suites worldleaves*).

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::Entity;
use mc_core::nbt::{self, Nbt, NbtCompound};
use mc_golden::{load, Record};
use mc_jvm::JString;

/// World.randomTickLCG and the cave-sound cooldown in the player suites (as the probe).
const TICK_LCG: i32 = 0x5DEECE6;
const TICK_SOUND_COOLDOWN: i32 = 300;
/// The probe's Math.random() reseed (ServerProbe.MATH_SEED), made after the player is in the world.
const MATH_SEED: i64 = 4242;

/// The item entities as the probe lists them: (x, y, z) bits, id, size, damage, pickUpDelay, age.
type Item = ([u64; 3], i32, i32, i32, i32, i32);

fn items(world: &mc_core::world::World) -> Vec<Item> {
    world
        .entities()
        .filter_map(|e| match e {
            Entity::Item(i) => Some((
                [i.base.x.to_bits(), i.base.y.to_bits(), i.base.z.to_bits()],
                i.stack.id,
                i.stack.size,
                i.stack.metadata,
                i.pickup_delay,
                i.age,
            )),
            _ => None,
        })
        .collect()
}

/// The probe's hash: h = 31 * h + value over the bits of x, y, z and the ints, Java long arithmetic.
fn items_hash(items: &[Item]) -> i64 {
    let mut h: i64 = 0;
    for (p, id, size, damage, delay, age) in items {
        for b in p {
            h = h.wrapping_mul(31).wrapping_add(*b as i64);
        }
        for v in [*id, *size, *damage, *delay, *age] {
            h = h.wrapping_mul(31).wrapping_add(v as i64);
        }
    }
    h
}

fn golden_items(records: &[&Record]) -> Vec<Item> {
    records
        .iter()
        .map(|r| {
            (
                [r.v(1).d().to_bits(), r.v(2).d().to_bits(), r.v(3).d().to_bits()],
                r.v(4).i(),
                r.v(5).i(),
                r.v(6).i(),
                r.v(7).i(),
                r.v(8).i(),
            )
        })
        .collect()
}

fn check(file: &str, seed: i64) {
    let records = load(file);
    let started = mc_core::server::start_with(seed, WorldGeneratorType::Default, true);
    let mut world = started.world;
    let generated = records.iter().find(|r| r.op == "worldrandom").expect("worldrandom record").v(0).l();
    assert_eq!(world.random.internal_seed(), generated, "{file}: World.random after generation");
    world.random_tick_lcg = TICK_LCG;
    world.spawn_animals = false;
    world.ambient_sound_cooldown = TICK_SOUND_COOLDOWN;
    let (sx, sz) = (started.spawn.0, started.spawn.2);
    let mut sy = 255;
    while sy > 0 && world.get_block(sx, sy - 1, sz) == 0 {
        sy -= 1;
    }
    world.players.push((sx as f64 + 0.5, sy as f64, sz as f64 + 0.5));
    world.init_weather_and_darkness();
    // the probe's reset after the player is made: the entity Randoms count from 0 and Math.random() is reseeded
    world.entity_randoms = 0;
    world.math_random = mc_jvm::JavaRandom::new(MATH_SEED);

    // tick 0: the items generation left (listed before the first tick)
    let states: Vec<_> = records.iter().filter(|r| r.op == "tickstate").collect();
    let first_state = records.iter().position(|r| r.op == "tickstate").expect("tickstate");
    let start_items: Vec<&Record> = records[..first_state].iter().filter(|r| r.op == "leafitems").collect();
    let start_hash = records.iter().find(|r| r.op == "leafitem" && r.v(0).i() == 0).expect("leafitem tick 0");
    assert_eq!(items(&world), golden_items(&start_items), "{file}: item entities before the first tick");
    assert_eq!(items_hash(&items(&world)), start_hash.v(2).l(), "{file}: item hash before the first tick");
    assert_eq!(items(&world).len() as i32, start_hash.v(1).i());

    let n = states.len();
    assert_eq!(n, 600, "{file}: ticks");
    let orders: Vec<_> = records.iter().filter(|r| r.op == "tickorder").collect();
    let mut max_items = 0;
    let mut item_changes = 0;
    let mut last_count = start_items.len();
    let mut dropped_ticks = Vec::new();
    for (k, r) in states.iter().enumerate() {
        let t = k as i32 + 1;
        // the ticking chunks in the probe's HashSet order (identity hashes), as oracle_ticks
        let o = orders[k];
        let order: Vec<(i32, i32, i32)> = (0..(o.tokens.len() - 1) / 3).map(|j| (o.v(1 + 3 * j).i(), o.v(2 + 3 * j).i(), o.v(3 + 3 * j).i())).collect();
        world.identity_override = Some(order.iter().map(|&(x, z, id)| ((x, z), id)).collect());
        world.tick_server();
        let want_order: Vec<(i32, i32)> = order.iter().map(|&(x, z, _)| (x, z)).collect();
        assert_eq!(world.ticking_chunk_order(), want_order, "{file}: tick {t}: ticking-chunk iteration order");

        let its = items(&world);
        let leaf = records.iter().find(|p| p.op == "leafitem" && p.v(0).i() == t).expect("leafitem");
        assert_eq!(its.len() as i32, leaf.v(1).i(), "{file}: tick {t}: item entities");
        assert_eq!(items_hash(&its), leaf.v(2).l(), "{file}: tick {t}: item entities' state");
        if its.len() != last_count {
            item_changes += 1;
            dropped_ticks.push(t);
        }
        last_count = its.len();
        max_items = max_items.max(its.len());
        let mr = records.iter().find(|p| p.op == "mathrandom" && p.v(0).i() == t).expect("mathrandom");
        assert_eq!(world.math_random.internal_seed(), mr.v(1).l(), "{file}: tick {t}: Math.random()");

        let w = &world.weather;
        let pending = world.scheduled_ticks().count();
        let ours = (world.time, world.random.internal_seed(), w.rain_time, w.thunder_time, w.raining, w.thundering, world.ambient_darkness, pending as i32);
        let gold = (r.v(1).l(), r.v(2).l(), r.v(3).i(), r.v(4).i(), r.v(5).z(), r.v(6).z(), r.v(7).i(), r.v(8).i());
        assert_eq!(ours, gold, "{file}: tick {t}: (time, World.random, rain, thunder, raining, thundering, darkness, pending)");
        assert_eq!(world.random_tick_lcg, r.v(9).i(), "{file}: tick {t}: randomTickLCG");
    }

    // the items at the end (listed after the last tick)
    let last_state = records.iter().rposition(|r| r.op == "tickstate").expect("tickstate");
    let end_items: Vec<&Record> = records[last_state..].iter().filter(|r| r.op == "leafitems").collect();
    assert_eq!(items(&world), golden_items(&end_items), "{file}: item entities after the last tick");
    let spawned = items(&world).len() - start_items.len();
    assert!(spawned > 0, "{file}: leaf decay should drop items in the first 600 ticks");

    // every saved chunk, as oracle_ticks compares them (the item entities are not saved: Entities is empty)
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
    assert!(bad.is_empty(), "{file}: {} of {} chunks differ after the ticks, e.g. {:?}", bad.len(), golden.len(), &bad[..bad.len().min(10)]);
    eprintln!(
        "leaves ({file}): {n} ticks identical; item entities {} at tick 0, {} at most, {} at the end ({spawned} dropped in {item_changes} ticks, e.g. {:?}); {} saved chunks identical",
        start_items.len(),
        max_items,
        items(&world).len(),
        &dropped_ticks[..dropped_ticks.len().min(5)],
        golden.len(),
    );
}

#[test]
fn leaves_decay_matches_oracle_seed3() {
    check("worldleaves3.golden", 3);
}

#[test]
fn leaves_decay_matches_oracle_seed42() {
    check("worldleaves.golden", 42);
}
