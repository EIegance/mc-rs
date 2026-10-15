//! Differential test (D204): the craters of primed TNT (power 4) in mixed terrain - layers of stone, dirt, sand, gravel,
//! cobblestone, planks and glass; obsidian, bedrock and glass shields; water slabs and columns; a chain of TNT blocks; an
//! offset TNT in a random mix; a mix with tough blocks (iron, bookshelves, water, lava, panes, fences); four blasts in the
//! natural terrain of seed 3. Every packet (the explosion packets with their block lists, the block changes, the drops),
//! the entities, the World.random after each tick, and at the end each region's blocks are identical
//! (oracle/golden/worldtntcrater.golden, ScenarioTntcrater).

mod common;
use common::*;
use mc_core::entity::{Entity, PrimedTntEntity};

#[test]
fn tntcrater_matches_oracle() {
    let mut run = start("worldtntcrater.golden");
    run.server.world.spawn_animals = true;
    run.server.world.do_mob_spawning = false;
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 171);
    let mut total = 0usize;
    let mut explosions = 0;
    let mut craters = 0;
    for k in 0..ticks {
        let t = k as i32 + 1;
        for r in run.records.iter().filter(|r| matches!(r.op.as_str(), "wfill" | "wbox" | "ctnt") && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            match r.op.as_str() {
                "wfill" => {
                    for x in r.v(1).i()..=r.v(4).i() {
                        for y in r.v(2).i()..=r.v(5).i() {
                            for z in r.v(3).i()..=r.v(6).i() {
                                set_block_at(&mut run, t, x, y, z, r.v(7).i(), 0, 2);
                            }
                        }
                    }
                }
                "wbox" => {
                    let bytes = r.bytes(7).to_vec();
                    let mut n = 0;
                    for x in r.v(1).i()..=r.v(4).i() {
                        for y in r.v(2).i()..=r.v(5).i() {
                            for z in r.v(3).i()..=r.v(6).i() {
                                set_block_at(&mut run, t, x, y, z, bytes[n] as i32, bytes[n + 1] as i32, 2);
                                n += 2;
                            }
                        }
                    }
                    assert_eq!(n, bytes.len());
                }
                _ => {
                    let mut tnt = PrimedTntEntity::new(r.v(1).d(), r.v(2).d(), r.v(3).d());
                    tnt.fuse = r.v(4).i();
                    assert!(run.server.add_entity_at(Entity::PrimedTnt(tnt), t));
                }
            }
        }
        // the region dumps of the final iteration: the blocks of every region, before that tick
        for r in run.records.iter().filter(|r| r.op == "crater" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let bytes = r.bytes(7).to_vec();
            let mut n = 0;
            let mut diff = Vec::new();
            for x in r.v(1).i()..=r.v(4).i() {
                for y in r.v(2).i()..=r.v(5).i() {
                    for z in r.v(3).i()..=r.v(6).i() {
                        let have = (run.server.world.get_block(x, y, z), run.server.world.get_block_metadata(x, y, z));
                        if (have.0 as u8, have.1 as u8) != (bytes[n], bytes[n + 1]) && diff.len() < 8 {
                            diff.push(((x, y, z), have, (bytes[n], bytes[n + 1])));
                        }
                        n += 2;
                    }
                }
            }
            assert!(diff.is_empty(), "tick {t}: the blocks of region {craters} differ at (pos, have, want): {diff:?}");
            craters += 1;
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        compare_estates(&run.records, &mut run.server.world, t);
        compare(&mut run, t, &[]);
        total += want_for(&run.records, t).len();
        explosions += want_for(&run.records, t).iter().filter(|w| w.0 == 60).count();
    }
    assert_eq!(craters, 34);
    assert!(explosions >= 10, "explosion packets were sent");
    eprintln!("tntcrater: {total} packets in {ticks} ticks identical ({explosions} explosion packets, {craters} crater regions)");
}
