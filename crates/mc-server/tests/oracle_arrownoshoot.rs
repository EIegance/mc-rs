//! Differential test (D224): arrows with no shooter (a dispenser's: the arrow is its own, non-living attacker) and arrows whose shooter
//! has left the world, falling into walled cells of 19 kinds of mobs on hard difficulty and onto the player, who is killed by one
//! (oracle/golden/worldarrownoshoot.golden, ScenarioArrownoshoot). The packets of both connections and every entity's state match the
//! original's.

mod common;
use common::*;
use mc_core::entity::{ArrowEntity, Entity, MobKind};

fn mob_kind(kind: i32) -> MobKind {
    match kind {
        50 => MobKind::Creeper,
        51 => MobKind::Skeleton,
        52 => MobKind::Spider,
        54 => MobKind::Zombie,
        55 => MobKind::Slime,
        57 => MobKind::ZombiePigman,
        58 => MobKind::Enderman,
        59 => MobKind::CaveSpider,
        60 => MobKind::Silverfish,
        61 => MobKind::Blaze,
        66 => MobKind::Witch,
        90 => MobKind::Pig,
        91 => MobKind::Sheep,
        92 => MobKind::Cow,
        93 => MobKind::Chicken,
        95 => MobKind::Wolf,
        97 => MobKind::SnowGolem,
        98 => MobKind::Ocelot,
        120 => MobKind::Villager,
        other => panic!("placed entity {other} is not known"),
    }
}

#[test]
fn arrownoshoot_matches_oracle() {
    let mut run = start("worldarrownoshoot.golden");
    run.server.world.spawn_animals = true;
    run.server.world.do_mob_spawning = false;
    let seed = run.records.iter().find(|r| r.op == "itemrandom").expect("the pinned seed").v(0).l();
    run.server.world.item_random = Some(mc_jvm::JavaRandom::new(seed));
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 140);
    let ops = ["hdiff", "wtime", "wfill", "bmmob", "bmarrow", "bmhp", "bmgone", "health"];
    let script: Vec<mc_golden::Record> = run.records.iter().filter(|r| ops.contains(&r.op.as_str())).cloned().collect();
    let mut second: Option<u64> = None;
    let mut total = 0usize;
    let mut mob_ids: Vec<u64> = Vec::new();
    // (the network ids from the time the mobs were made: the arrow's spawn packet names its shooter, which may be gone)
    let mut mob_nids: Vec<i32> = Vec::new();
    for k in 0..ticks {
        let t = k as i32 + 1;
        if t == 40 {
            let i = run.server.login_at("probe2", t);
            second = Some(run.server.net().players[i].eid);
            for r in run.records.iter().filter(|r| r.op == "clientpkt2").cloned().collect::<Vec<_>>() {
                run.server.queue_incoming(i, r.v(0).i(), r.bytes(1).to_vec());
            }
        }
        for r in script.iter().filter(|r| r.v(0).i() == t) {
            let eid = run.eid;
            match r.op.as_str() {
                "hdiff" => run.server.world.difficulty = r.v(1).i(),
                "wtime" => run.server.world.day_time = r.v(1).l(),
                "wfill" => {
                    let (x0, y0, z0, x1, y1, z1, id, meta, flags) = (r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i(), r.v(6).i(), r.v(7).i(), r.v(8).i(), r.v(9).i());
                    for x in x0..=x1 {
                        for y in y0..=y1 {
                            for z in z0..=z1 {
                                set_block_at(&mut run, t, x, y, z, id, meta, flags);
                            }
                        }
                    }
                }
                "bmarrow" => {
                    let mut a = ArrowEntity::new(r.v(1).d(), r.v(2).d(), r.v(3).d(), run.server.world.entity_randoms);
                    a.dispense(r.v(4).d(), r.v(5).d(), r.v(6).d(), r.v(7).f(), r.v(8).f());
                    // mode 2: the ghost (the mob that has left the world, made last) is the shooter, mode 3: the skeleton (made first)
                    match r.v(9).i() {
                        2 => {
                            a.shooter = Some(*mob_ids.last().expect("the ghost"));
                            a.shooter_network_id = mob_nids[mob_ids.len() - 1];
                        }
                        3 => {
                            a.shooter = Some(mob_ids[0]);
                            a.shooter_network_id = mob_nids[0];
                        }
                        _ => {}
                    }
                    assert!(run.server.add_entity_at(Entity::Arrow(a), t));
                }
                "bmmob" => {
                    let (kind, x, y, z, yaw) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f());
                    let mut m = run.server.world.new_animal(mob_kind(kind), x, y, z);
                    mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
                    assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
                    mob_ids.push(*run.server.world.entity_order.last().expect("the new mob"));
                    mob_nids.push(run.server.world.entity_map[mob_ids.last().unwrap()].base().network_id);
                }
                "bmhp" => {
                    let id = mob_ids[r.v(1).i() as usize];
                    if let Some(Entity::PathMob(m)) = run.server.world.entity_map.get_mut(&id) {
                        m.living.health = r.v(2).f();
                    }
                }
                "bmgone" => {
                    let id = mob_ids[r.v(1).i() as usize];
                    run.server.world.entity_map.get_mut(&id).expect("the ghost").base_mut().removed = true;
                }
                "health" => {
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                        p.living.health = r.v(1).f();
                    }
                }
                other => unreachable!("{other}"),
            }
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        compare_estates(&run.records, &mut run.server.world, t);
        compare(&mut run, t, &[]);
        if let Some(eid) = second {
            let net = run.server.net();
            let sent2 = net.players.iter().chain(net.departed.iter()).find(|p| p.eid == eid).expect("the second player").sent.clone();
            compare_sent(&run.records, &sent2, t, "sent2", &[]);
        }
        total += want_for(&run.records, t).len() + want_for_tag(&run.records, t, "sent2").len();
    }
    eprintln!("arrownoshoot: {total} packets in {ticks} ticks identical");
}
