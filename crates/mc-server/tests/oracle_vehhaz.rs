//! Differential test (D218): boats and minecarts with a mob rider (a zombie, a creeper, a pig) struck by lightning, and TNT blasts
//! (unlit and lit by the player) that break boats and minecarts (empty, with a rider, a chest minecart) at several distances
//! (oracle/golden/worldvehhaz.golden, ScenarioVehhaz). The packets of both connections and every entity's state match the original's.

mod common;
use common::*;
use mc_core::entity::{Entity, MobKind, PrimedTntEntity};

#[test]
fn vehhaz_matches_oracle() {
    let mut run = start("worldvehhaz.golden");
    run.server.world.spawn_animals = false;
    run.server.world.do_mob_spawning = false;
    let seed = run.records.iter().find(|r| r.op == "itemrandom").expect("the pinned seed").v(0).l();
    run.server.world.item_random = Some(mc_jvm::JavaRandom::new(seed));
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 160);
    let ops = ["hdiff", "wfill", "wtime", "wbolt", "vrider", "ctnt", "health"];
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
                "wbolt" => {
                    let (x, y, z) = (r.v(1).d(), r.v(2).d(), r.v(3).d());
                    run.server.world_edit_at(t, |w| w.add_lightning_bolt(x, y, z));
                }
                "vrider" => {
                    let (x, y, z, vehicle, mob) = (r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).i(), r.v(5).i());
                    let e = match vehicle {
                        0 => run.server.world.new_boat(x, y, z),
                        v => run.server.world.new_minecart(v - 1, x, y, z),
                    };
                    assert!(run.server.add_entity_at(e, t));
                    let vid = *run.server.world.entity_order.last().expect("the new vehicle");
                    if mob >= 0 {
                        let mk = match mob {
                            54 => MobKind::Zombie,
                            90 => MobKind::Pig,
                            50 => MobKind::Creeper,
                            other => panic!("placed entity {other} is not known"),
                        };
                        let mut m = run.server.world.new_animal(mk, x, y, z);
                        mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, 0.0, 0.0);
                        assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
                        let mid = *run.server.world.entity_order.last().expect("the new mob");
                        // Entity.startRiding(vehicle)
                        run.server.world_edit_at(t, |w| {
                            let e = w.entity_map.get_mut(&mid).expect("the mob").base_mut();
                            e.riding_pitch_delta = 0.0;
                            e.riding_yaw_delta = 0.0;
                            e.vehicle = Some(vid);
                            w.entity_map.get_mut(&vid).expect("the vehicle").base_mut().rider = Some(mid);
                        });
                    }
                }
                "ctnt" => {
                    let mut tnt = PrimedTntEntity::new(r.v(1).d(), r.v(2).d(), r.v(3).d());
                    tnt.fuse = r.v(4).i();
                    if r.v(5).i() == 1 {
                        tnt.igniter = Some(eid);
                    }
                    assert!(run.server.add_entity_at(Entity::PrimedTnt(tnt), t));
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
    eprintln!("vehhaz: {total} packets in {ticks} ticks identical");
}
