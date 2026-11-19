//! Differential test (T6, N8): what the biome decides, free-running (oracle/golden/worldbiomeai.golden, ScenarioBiomeai, the scaffolding of
//! oracle_nightspawn and oracle_naturalocelot): the chunks round the player painted in a grid of nine biomes (desert, jungle, ice
//! plains, mushroom island, swamp, ocean, taiga, plains, ice mountains), night with a full moon, mob spawning free on all along (every
//! biome's entries for monsters, animals, water creatures and bats), a snow golem on a platform in eight of the cells (fire damage in
//! the hot biomes, a trail of snow in the cold ones, rain damage) and rain, snow and ice by biome from tick 150 to 700. Both the
//! connection and every entity's state match the original's, with the spawner's chunk map in the original's identity-hash order.

mod common;
use common::*;

#[test]
fn biomeai_matches_oracle() {
    let mut run = start("worldbiomeai.golden");
    run.server.world.spawn_animals = true;
    run.server.world.spawn_monsters = true;
    let cal = run.records.iter().find(|r| r.op == "calendar").expect("calendar").clone();
    run.server.world.calendar = (cal.v(0).i(), cal.v(1).i());
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 880);
    let orders: Vec<mc_golden::Record> = run.records.iter().filter(|r| r.op == "spawnorder").cloned().collect();
    assert_eq!(orders.len(), ticks - 1);
    let limit = std::env::var("NIGHT_TICKS").ok().and_then(|v| v.parse::<usize>().ok()).unwrap_or(ticks - 1);
    let mut total = 0usize;
    let mut entities = 0usize;
    // what the run saw (a golden without these would prove little): the kinds of mob that lived, the snow the golems and the weather left
    let mut kinds: std::collections::BTreeSet<String> = Default::default();
    let mut bats = 0usize;
    let mut golems: Vec<(i32, i32, i32)> = Vec::new();
    #[allow(clippy::needless_range_loop)]
    for k in 0..limit {
        let t = k as i32 + 1;
        if t == 1 {
            // setTimeOfDay(13800) and difficulty 2 before the first tick
            run.server.world.day_time = 13800;
            run.server.world.difficulty = 2;
        }
        for rec in run.records.iter().filter(|r| r.op == "wbiome" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (cx, cz, biome) = (rec.v(1).i(), rec.v(2).i(), rec.v(3).i());
            run.server.world.chunk_mut(cx, cz).expect("a loaded chunk").biomes.fill(biome as u8);
        }
        for rec in run.records.iter().filter(|r| r.op == "wweather" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            run.server.world.weather.raining = rec.v(1).i() != 0;
            run.server.world.weather.rain_time = rec.v(2).i();
        }
        // the probe's placed snow golems (mobat records), before their tick
        for r in run.records.iter().filter(|r| r.op == "mobat" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (kind, x, y, z, yaw) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f());
            let mut m = match kind {
                97 => {
                    golems.push((x.floor() as i32, y as i32, z.floor() as i32));
                    run.server.world.new_snow_golem(x, y, z)
                }
                95 => run.server.world.new_animal(mc_core::entity::MobKind::Wolf, x, y, z),
                other => panic!("placed entity {other} is not known"),
            };
            mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
            assert!(run.server.add_entity_at(mc_core::entity::Entity::PathMob(Box::new(m)), t));
        }
        // the probe's box and platforms, set (flags 2) before the tick they are recorded at
        for r in run.records.iter().filter(|r| r.op == "wfill" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            for x in r.v(1).i()..=r.v(4).i() {
                for y in r.v(2).i()..=r.v(5).i() {
                    for z in r.v(3).i()..=r.v(6).i() {
                        set_block_at(&mut run, t, x, y, z, r.v(7).i(), 0, 2);
                    }
                }
            }
        }
        let o = &orders[k];
        run.server.world.spawn_identity_override =
            Some((0..(o.tokens.len() - 1) / 3).map(|j| ((o.v(1 + 3 * j).i(), o.v(2 + 3 * j).i()), o.v(3 + 3 * j).i())).collect());
        set_identities(&mut run, k);
        run.server.tick();
        // MinecraftServer.tick: every 900 ticks the worlds are saved (after the tick; the golden stops short of it)
        if t % 900 == 0 {
            run.server.world.touch_saved_tags();
        }
        check_world(&mut run, k);
        entities = compare_estates(&run.records, &mut run.server.world, t);
        compare(&mut run, t, &[]);
        for e in run.server.world.entity_map.values() {
            match e {
                mc_core::entity::Entity::PathMob(m) => {
                    kinds.insert(format!("{:?}", m.kind));
                }
                mc_core::entity::Entity::Bat(_) => bats += 1,
                _ => {}
            }
        }
        total += want_for(&run.records, t).len();
    }
    // the snow layers (78) and ice (79) round each golem's platform, one tally per cell
    let tally: Vec<(i32, i32)> = golems
        .iter()
        .map(|&(gx, gy, gz)| {
            let (mut snow, mut ice) = (0, 0);
            for x in gx - 8..=gx + 8 {
                for z in gz - 8..=gz + 8 {
                    for y in gy..gy + 3 {
                        match run.server.world.get_block(x, y, z) {
                            78 => snow += 1,
                            79 => ice += 1,
                            _ => {}
                        }
                    }
                }
            }
            (snow, ice)
        })
        .collect();
    eprintln!("biomeai: snow and ice per platform {tally:?}");
    eprintln!("biomeai: kinds that lived {kinds:?}, bats seen {bats}");
    assert!(kinds.len() >= 5, "a run with few kinds proves little: {kinds:?}");
    eprintln!("biomeai: {total} packets in {limit} ticks identical, {entities} entities at the end");
}
