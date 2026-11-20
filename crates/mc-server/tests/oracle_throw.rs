//! Differential test: throwing. Snowballs at the ground, at a pig (six blocks, level) and at the second player (joined at
//! 40, hit at damage 0: nothing happens to it), 40 eggs at the ground (the one-in-eight chicken roll, baby chickens
//! facing the egg's yaw; one in 32 gives four), a snowball straight up, and an ender pearl onto the ground (the thrower
//! teleported to the pearl's position, fall distance cleared, 5 of fall damage). The throws' sound pitch (the static
//! Item.random pinned), the thrown entities' flight, their spawn packets, the chickens, the teleport packet, the
//! inventory's stacks as the scenario gives them; every packet of both connections and every entity's state match the
//! original's (oracle/golden/worldthrow.golden, oracle ScenarioThrow).

mod common;
use common::*;
use mc_core::entity::{Entity, MobKind};
use std::collections::HashSet;

#[test]
fn throw_matches_oracle() {
    let mut run = start("worldthrow.golden");
    run.server.world.spawn_animals = true;
    // the scenario turns the gamerule doMobSpawning off before the first tick and pins Item.random
    run.server.world.do_mob_spawning = false;
    let seed = run.records.iter().find(|r| r.op == "itemrandom").expect("the pinned seed").v(0).l();
    run.server.world.item_random = Some(mc_jvm::JavaRandom::new(seed));
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 300);
    let mobs: Vec<(i32, f64, f64, f64, f32)> =
        run.records.iter().filter(|r| r.op == "mob").map(|r| (r.v(0).i(), r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).f())).collect();
    assert_eq!(mobs.len(), 1);
    // the stacks the scenario puts in the hotbar before a tick: (tick, slot, item, count)
    let gives: Vec<(i32, usize, i32, i32)> =
        run.records.iter().filter(|r| r.op == "given").map(|r| (r.v(0).i(), r.v(1).i() as usize, r.v(2).i(), r.v(3).i())).collect();
    assert_eq!(gives.len(), 5);
    let mut second: Option<(usize, u64)> = None;
    let mut total = 0usize;
    let mut chickens: HashSet<i32> = HashSet::new();
    let mut max_thrown = 0usize;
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
                assert_eq!(id, 90, "the scenario places a pig");
                let w = &mut run.server.world;
                let mut m = w.new_animal(MobKind::Pig, x, y, z);
                mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
                assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
            }
        }
        // what the scenario gives the player before a tick (the server's state; the packets are queued above)
        let eid = run.eid;
        for &(gt, slot, item, count) in &gives {
            if gt == t {
                if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                    p.inventory.items[slot] = Some(mc_core::item::ItemStack::new(item, count, 0));
                }
            }
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        compare_estates(&run.records, &mut run.server.world, t);
        compare(&mut run, t, &[]);
        for e in run.server.world.entity_map.values() {
            match e {
                Entity::PathMob(m) if m.kind == MobKind::Chicken => {
                    chickens.insert(m.base.network_id);
                }
                _ => {}
            }
        }
        let thrown = run.server.world.entity_map.values().filter(|e| matches!(e, Entity::Thrown(_))).count();
        max_thrown = max_thrown.max(thrown);
        if let Some((_, eid)) = second {
            let net = run.server.net();
            let sent2 = net.players.iter().chain(net.departed.iter()).find(|p| p.eid == eid).expect("the second player").sent.clone();
            compare_sent(&run.records, &sent2, t, "sent2", &[]);
        }
        total += want_for(&run.records, t).len() + want_for_tag(&run.records, t, "sent2").len();
    }
    eprintln!(
        "throw: {total} packets in 300 ticks identical; {} chickens hatched, up to {max_thrown} throwables in flight, {} entity hits",
        chickens.len(),
        run.server.world.projectile_entity_hits
    );
    assert!(!chickens.is_empty(), "the eggs hatched no chicken: the roll is not exercised");
}
