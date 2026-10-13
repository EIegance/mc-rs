//! Differential test (D147): block entities leave with their block and are created for a block that has one. Twenty-four
//! cells of block entity blocks (every 1.6.4 BlockWithBlockEntity and comparator id, the skulls with and without the
//! drop bit) are set, then replaced by air, stone, another block entity block and the same id with another metadata,
//! then set to what they are (no change) and to air; the saved chunks' TileEntities (`writeChunkToNbt`, the TileTicks
//! left out as the light suite does) are compared after each stage (oracle/golden/worldblockents.golden, ScenarioBlockents).

#[allow(dead_code)]
mod common;
use common::*;
use mc_core::entity::Entity;
use mc_core::nbt::{self, NamedCompound, Nbt, NbtCompound};
use mc_jvm::JString;

/// The chunk's NBT as `writeChunkToNbt` writes it: the Level compound, without TileTicks.
fn chunk_bytes(world: &mc_core::world::World, cx: i32, cz: i32) -> Vec<u8> {
    let mut root = NbtCompound::new();
    let mut level = world.chunk(cx, cz).expect("the saved chunk is loaded").write_nbt(world.time, true, &[]);
    level.remove("TileTicks");
    root.put("Level", Nbt::Compound(level));
    nbt::write(&NamedCompound { name: JString::new(), compound: root }).unwrap()
}

fn without_ticks(mut root: NbtCompound) -> Vec<u8> {
    let mut level = root.get_compound("Level").unwrap().copy();
    level.remove("TileTicks");
    root.put("Level", Nbt::Compound(level));
    nbt::write(&NamedCompound { name: JString::new(), compound: root }).unwrap()
}

#[test]
fn blockents_matches_oracle() {
    let mut run = start("worldblockents.golden");
    run.server.world.spawn_animals = true;
    // the probe turns the gamerule doMobSpawning off at its first tick
    run.server.world.do_mob_spawning = false;
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 20);
    let states: Vec<_> = run.records.iter().filter(|r| r.op == "pstate").cloned().collect();
    assert_eq!(states.len(), 20);
    let mut sets = 0;
    let mut saved = 0;
    #[allow(clippy::needless_range_loop)]
    for k in 0..ticks {
        let t = k as i32 + 1;
        // the probe's block sets of this iteration (flags 2), in order, before the tick
        for r in run.records.iter().filter(|r| r.op == "put" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let w = &mut run.server.world;
            w.set_block_with_metadata(r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i(), 2);
            sets += 1;
        }
        // the saved chunks of the row as the probe wrote them at this iteration (the state before this tick)
        for r in run.records.iter().filter(|r| r.op == "bechunk" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (cx, cz) = (r.v(1).i(), r.v(2).i());
            let want = without_ticks(nbt::read(r.bytes(3)).unwrap().compound);
            let have = chunk_bytes(&run.server.world, cx, cz);
            assert!(have == want, "tick {t}: the saved chunk {cx},{cz} differs (its block entities)");
            saved += 1;
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        compare_estates(&run.records, &run.server.world, t);
        // the first player's state: position, velocity, fall distance, health, food, saturation, exhaustion
        let s = &states[k];
        match run.server.world.entity_map.get(&run.eid) {
            Some(Entity::Player(p)) => {
                let have: Vec<u64> = vec![
                    p.base.x.to_bits(),
                    p.base.y.to_bits(),
                    p.base.z.to_bits(),
                    p.base.yaw.to_bits() as u64,
                    p.living.pitch.to_bits() as u64,
                    p.base.velocity_x.to_bits(),
                    p.base.velocity_y.to_bits(),
                    p.base.velocity_z.to_bits(),
                    p.base.fall_distance.to_bits() as u64,
                    p.base.on_ground as u64,
                    p.living.health.to_bits() as u64,
                    p.food_level as u64,
                    p.saturation.to_bits() as u64,
                    p.exhaustion.to_bits() as u64,
                ];
                let want: Vec<u64> = vec![
                    s.v(1).d_bits(),
                    s.v(2).d_bits(),
                    s.v(3).d_bits(),
                    s.v(4).f_bits() as u64,
                    s.v(5).f_bits() as u64,
                    s.v(7).d_bits(),
                    s.v(8).d_bits(),
                    s.v(9).d_bits(),
                    s.v(10).f_bits() as u64,
                    s.v(11).z() as u64,
                    s.v(12).f_bits() as u64,
                    s.v(13).i() as u64,
                    s.v(14).f_bits() as u64,
                    s.v(15).f_bits() as u64,
                ];
                let names = ["x", "y", "z", "yaw", "pitch", "vx", "vy", "vz", "fall", "onGround", "health", "food", "saturation", "exhaustion"];
                for i in 0..have.len() {
                    assert_eq!(have[i], want[i], "tick {t}: the player state field {} (f32 / f64 as raw bits)", names[i]);
                }
            }
            _ => panic!("the first player is gone at tick {t}"),
        }
        compare(&mut run, t, &[]);
    }
    assert_eq!(sets, 105, "every block set of the probe was applied");
    assert_eq!(saved, run.records.iter().filter(|r| r.op == "bechunk").count(), "every saved chunk of the probe was compared");
    eprintln!("blockents: {sets} block sets and {saved} saved chunks in {ticks} ticks identical");
}
