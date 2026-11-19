//! Differential test: four wild horses, initialized as the population does, fed and poked, one killed (oracle/golden/
//! worldhorses.golden, ScenarioHorses).

mod common;
use common::*;
use mc_core::entity::{Entity, MobKind};

#[test]
fn horses_matches_oracle() {
    let mut run = start("worldhorses.golden");
    run.server.world.spawn_animals = true;
    // the probe turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    for r in run.records.iter().filter(|r| r.op == "horsehash") {
        run.server.net().jump_hashes.insert(r.v(0).i(), r.v(1).i());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 500);
    let mobs: Vec<(i32, f64, f64, f64, f32)> =
        run.records.iter().filter(|r| r.op == "mob").map(|r| (r.v(0).i(), r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).f())).collect();
    assert_eq!(mobs.len(), 4);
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
                let kind = match id {
                    100 => MobKind::Horse,
                    _ => unreachable!(),
                };
                let w = &mut run.server.world;
                let mut m = w.new_animal(kind, x, y, z);
                mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
                assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
            }
        }
        if t == 2 {
            // the scenario initializes them in order, the group's data shared
            let ids: Vec<u64> = run.server.world.entity_order.iter().rev().take(mobs.len()).rev().copied().collect();
            run.server.world.horse_group = None;
            for id in ids {
                run.server.world.initialize_horse(id);
            }
        }
        if t == 2 {
            let eid = run.eid;
            if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                for (slot, id, n) in [(0, 296, 8), (1, 353, 8), (2, 260, 8), (3, 297, 4), (4, 170, 4), (5, 322, 2), (6, 280, 4), (7, 267, 1)] {
                    p.inventory.items[slot] = Some(mc_core::item::ItemStack::new(id, n, 0));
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
    eprintln!("horses: {total} packets in 500 ticks identical");
}
