//! Differential test (D224): dispensed snowballs and eggs (no thrower: `DamageSource.thrown(entity, null)` has no attacker) falling into
//! walled cells of an enderman (it teleports), a zombie, a skeleton, a creeper, a spider, a zombie pigman, a villager, a slime, a
//! silverfish, a witch, a wolf, an ocelot, a snow golem, a blaze (3 damage from a snowball), a bat, a minecart and a boat; and the
//! player's own snowball and egg thrown at two endermen standing in the open (oracle/golden/worldthrowmobs.golden,
//! ScenarioThrowmobs). The packets of both connections and every entity's state match the original's.

mod common;
use common::*;
use mc_core::entity::{Entity, MobKind, ThrownEntity, ThrownKind};

fn mob_kind(kind: i32) -> MobKind {
    match kind {
        50 => MobKind::Creeper,
        51 => MobKind::Skeleton,
        52 => MobKind::Spider,
        54 => MobKind::Zombie,
        55 => MobKind::Slime,
        57 => MobKind::ZombiePigman,
        58 => MobKind::Enderman,
        60 => MobKind::Silverfish,
        61 => MobKind::Blaze,
        66 => MobKind::Witch,
        95 => MobKind::Wolf,
        97 => MobKind::SnowGolem,
        98 => MobKind::Ocelot,
        120 => MobKind::Villager,
        other => panic!("placed entity {other} is not known"),
    }
}

#[test]
fn throwmobs_match_oracle() {
    let mut run = start("worldthrowmobs.golden");
    run.server.world.spawn_animals = true;
    run.server.world.do_mob_spawning = false;
    let seed = run.records.iter().find(|r| r.op == "itemrandom").expect("the pinned seed").v(0).l();
    run.server.world.item_random = Some(mc_jvm::JavaRandom::new(seed));
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 130);
    let ops = ["hdiff", "wtime", "wfill", "give", "bmmob", "bmthrow"];
    let script: Vec<mc_golden::Record> = run.records.iter().filter(|r| ops.contains(&r.op.as_str())).cloned().collect();
    let mut second: Option<u64> = None;
    let mut total = 0usize;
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
                "give" => {
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                        p.inventory.items[r.v(1).i() as usize] = Some(mc_core::item::ItemStack::new(r.v(2).i(), r.v(3).i(), r.v(4).i()));
                    }
                }
                "bmthrow" => {
                    let kind = if r.v(9).i() == 332 { ThrownKind::Snowball } else { ThrownKind::Egg };
                    let mut s = ThrownEntity::new(kind, r.v(1).d(), r.v(2).d(), r.v(3).d(), run.server.world.entity_randoms);
                    s.dispense(r.v(4).d(), r.v(5).d(), r.v(6).d(), r.v(7).f(), r.v(8).f());
                    assert!(run.server.add_entity_at(Entity::Thrown(s), t));
                }
                "bmmob" => {
                    let (kind, x, y, z, yaw) = (r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f());
                    let e = match kind {
                        1000 => run.server.world.new_minecart(0, x, y, z),
                        1001 => run.server.world.new_boat(x, y, z),
                        65 => {
                            let mut b = run.server.world.new_bat(x, y, z);
                            mc_core::world::World::set_position_and_angles(&mut b.base, &mut b.living, x, y, z, yaw, 0.0);
                            Entity::Bat(b)
                        }
                        k => {
                            let mut m = run.server.world.new_animal(mob_kind(k), x, y, z);
                            mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
                            Entity::PathMob(Box::new(m))
                        }
                    };
                    assert!(run.server.add_entity_at(e, t));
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
    eprintln!("throwmobs: {total} packets in {ticks} ticks identical");
}
