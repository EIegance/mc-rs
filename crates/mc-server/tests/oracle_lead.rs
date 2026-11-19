//! Differential test (D184): leads (oracle/golden/worldlead.golden, ScenarioLead). A lead in hand ties a cow, a pig, a sheep, a
//! chicken, an iron golem and a wolf to the player (`MobEntity.interact`, the attach packets); they wander on their leashes (the
//! walk towards the holder from 4 blocks, the pull from 6); a click on the fence makes a knot (`LeadItem.attachLead`) and ties
//! the mobs to it; the knot clicked with a lead and no mob led goes, and the mobs it held drop their leads; a mob led by the
//! player is freed by an empty hand. The second player joins at 40 and sees the mobs leashed. The packets of both
//! connections and every entity's state match the original's.

mod common;
use common::*;
use mc_core::entity::{Entity, MobKind};

fn make(run: &mut Run, kind: i32, x: f64, y: f64, z: f64) -> Entity {
    let w = &mut run.server.world;
    let mut m = match kind {
        92 => w.new_animal(MobKind::Cow, x, y, z),
        90 => w.new_animal(MobKind::Pig, x, y, z),
        91 => w.new_animal(MobKind::Sheep, x, y, z),
        93 => w.new_chicken(x, y, z),
        95 => w.new_animal(MobKind::Wolf, x, y, z),
        99 => w.new_iron_golem(x, y, z),
        other => panic!("mob {other}"),
    };
    mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, 0.0, 0.0);
    Entity::PathMob(Box::new(m))
}

#[test]
fn lead_matches_oracle() {
    let mut run = start("worldlead.golden");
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
    let mut second: Option<u64> = None;
    let mut total = 0usize;
    for k in 0..ticks {
        let t = k as i32 + 1;
        if t == 40 {
            let i = run.server.login_at("probe2", t);
            second = Some(run.server.net().players[i].eid);
        }
        for r in run.records.iter().filter(|r| matches!(r.op.as_str(), "wfill" | "cmob" | "give") && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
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
                "give" => {
                    let eid = run.eid;
                    if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                        p.inventory.items[r.v(1).i() as usize] = Some(mc_core::item::ItemStack::new(r.v(2).i(), r.v(3).i(), r.v(4).i()));
                    }
                }
                _ => {
                    let e = make(&mut run, r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d());
                    assert!(run.server.add_entity_at(e, t));
                }
            }
        }
        for r in run.records.iter().filter(|r| r.op == "ptp" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let idx = run.idx;
            run.server.teleport_player_at(idx, t, r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).f(), r.v(5).f());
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
    eprintln!("lead: {total} packets in {ticks} ticks identical");
}
