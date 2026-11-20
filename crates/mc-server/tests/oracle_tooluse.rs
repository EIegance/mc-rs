//! Differential tests (D145): the everyday tool items. `buckets`: a bucket used on the air (water and lava taken from
//! sources, flowing water refused, a stack of two with a full inventory, water and lava emptied on a floor, against a wall,
//! onto tall grass and a torch, into water, into the sky) and a cow milked. `tooluse`: flint and steel (floor, side,
//! ceiling, a filled cell, the last use, broken, on planks, TNT lit by hand), hoes of every tier on grass, dirt and other
//! blocks. `bonemeal`: bone meal on saplings, crops, stems, mushrooms, cocoa and grass. A second player (joined at 40)
//! watches. Both connections and every entity's state match the original's (oracle/golden/world{buckets,tooluse,bonemeal}
//! .golden, oracle ScenarioBuckets / ScenarioTooluse / ScenarioBonemeal). Block sets of the stage (`fill`, `put`, flags 2)
//! and the held stacks (`held`) are applied at their ticks.

mod common;
use common::*;
use mc_core::entity::{Entity, MobKind};

fn run_scenario(golden: &str, ticks_expected: usize, label: &str) {
    let mut run = start(golden);
    run.server.world.spawn_animals = true;
    // the probe turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    let seed = run.records.iter().find(|r| r.op == "itemrandom").expect("the pinned seed").v(0).l();
    run.server.world.item_random = Some(mc_jvm::JavaRandom::new(seed));
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, ticks_expected);
    let mobs: Vec<(i32, f64, f64, f64, f32)> =
        run.records.iter().filter(|r| r.op == "mob").map(|r| (r.v(0).i(), r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).f())).collect();
    let mut second: Option<(usize, u64)> = None;
    let mut total = 0usize;
    for k in 0..ticks {
        let t = k as i32 + 1;
        if t == 40 {
            let i = run.server.login_at("probe2", t);
            let eid = run.server.net().players[i].eid;
            for r in run.records.iter().filter(|r| r.op == "clientpkt2").cloned().collect::<Vec<_>>() {
                run.server.queue_incoming(i, r.v(0).i(), r.bytes(1).to_vec());
            }
            second = Some((i, eid));
        }
        if t == 2 {
            for &(id, x, y, z, yaw) in &mobs {
                assert_eq!(id, 92);
                let w = &mut run.server.world;
                let mut m = w.new_animal(MobKind::Cow, x, y, z);
                mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
                assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
            }
        }
        // the stage the probe built at this tick (flags 2: no neighbour updates), in record order
        for r in run.records.iter().filter(|r| (r.op == "fill" || r.op == "put") && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            if r.op == "fill" {
                for x in r.v(1).i()..=r.v(4).i() {
                    for y in r.v(2).i()..=r.v(5).i() {
                        for z in r.v(3).i()..=r.v(6).i() {
                            set_block_at(&mut run, t, x, y, z, r.v(7).i(), 0, 2);
                        }
                    }
                }
            } else {
                set_block_at(&mut run, t, r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i(), 2);
            }
        }
        let eid = run.eid;
        // the stack in the selected slot (0) for this tick's right-click; a full inventory (junk in slots 1 - 35)
        for r in run.records.iter().filter(|r| r.op == "held" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                p.inventory.items[0] = Some(mc_core::item::ItemStack::new(r.v(1).i(), r.v(2).i(), r.v(3).i()));
            }
        }
        if run.records.iter().any(|r| r.op == "fillinv" && r.v(0).i() == t) {
            if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                for j in 1..36 {
                    p.inventory.items[j] = Some(mc_core::item::ItemStack::new(4, 64, 0));
                }
            }
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        compare_estates(&run.records, &mut run.server.world, t);
        compare(&mut run, t, &[]);
        if let Some((_, eid)) = second {
            let net = run.server.net();
            let sent2 = net.players.iter().chain(net.departed.iter()).find(|p| p.eid == eid).expect("the second player").sent.clone();
            compare_sent(&run.records, &sent2, t, "sent2", &[]);
        }
        total += want_for(&run.records, t).len() + want_for_tag(&run.records, t, "sent2").len();
    }
    eprintln!("{label}: {total} packets in {ticks} ticks identical");
}

#[test]
fn buckets_match_oracle() {
    run_scenario("worldbuckets.golden", 280, "buckets");
}

/// A glass bottle used on water: a stack of two (one is left) and a single one (ScenarioBottles, D166).
#[test]
fn bottles_match_oracle() {
    run_scenario("worldbottles.golden", 30, "bottles");
}

#[test]
fn tooluse_match_oracle() {
    run_scenario("worldtooluse.golden", 420, "tooluse");
}

#[test]
fn bonemeal_match_oracle() {
    run_scenario("worldbonemeal.golden", 820, "bonemeal");
}
