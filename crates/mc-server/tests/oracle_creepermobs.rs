//! Differential test (D184): explosions hurting mobs (oracle/golden/worldcreepermobs.golden, ScenarioCreepermobs). A primed
//! TNT with no igniter and one lit by the player blast a zombie, a cow, a bat, a pig, a skeleton, a zombie pigman, an
//! enderman, a villager, a sheep and a zombie standing around them (each kind's `takeDamage` chain with the blast's
//! attacker: none, or the player), and a creeper that walks up to the player explodes beside a cow, a pig and a sheep.
//! The packets of both connections and every entity's state match the original's.

mod common;
use common::*;
use mc_core::entity::{Entity, MobKind, PrimedTntEntity};

fn make(run: &mut Run, kind: i32, x: f64, y: f64, z: f64, yaw: f32) -> Entity {
    let w = &mut run.server.world;
    let mut m = match kind {
        54 => w.new_animal(MobKind::Zombie, x, y, z),
        92 => w.new_animal(MobKind::Cow, x, y, z),
        90 => w.new_animal(MobKind::Pig, x, y, z),
        91 => w.new_animal(MobKind::Sheep, x, y, z),
        51 => w.new_animal(MobKind::Skeleton, x, y, z),
        50 => w.new_animal(MobKind::Creeper, x, y, z),
        57 => w.new_animal(MobKind::ZombiePigman, x, y, z),
        58 => w.new_enderman(x, y, z),
        95 => w.new_animal(MobKind::Wolf, x, y, z),
        100 => w.new_animal(MobKind::Horse, x, y, z),
        98 => w.new_animal(MobKind::Ocelot, x, y, z),
        96 => w.new_animal(MobKind::MushroomCow, x, y, z),
        94 => w.new_animal(MobKind::Squid, x, y, z),
        55 => w.new_slime(x, y, z),
        62 => w.new_animal(MobKind::MagmaCube, x, y, z),
        60 => w.new_animal(MobKind::Silverfish, x, y, z),
        99 => w.new_iron_golem(x, y, z),
        97 => w.new_snow_golem(x, y, z),
        120 => w.new_villager(0, x, y, z),
        65 => {
            let mut b = w.new_bat(x, y, z);
            mc_core::world::World::set_position_and_angles(&mut b.base, &mut b.living, x, y, z, yaw, 0.0);
            return Entity::Bat(b);
        }
        other => panic!("mob {other}"),
    };
    mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
    Entity::PathMob(Box::new(m))
}

#[test]
fn creepermobs_matches_oracle() {
    let mut run = start("worldcreepermobs.golden");
    run.server.world.spawn_animals = true;
    run.server.world.do_mob_spawning = false;
    let seed = run.records.iter().find(|r| r.op == "itemrandom").expect("the pinned seed").v(0).l();
    run.server.world.item_random = Some(mc_jvm::JavaRandom::new(seed));
    for r in run.records.iter().filter(|r| r.op == "horsehash") {
        run.server.net().jump_hashes.insert(r.v(0).i(), r.v(1).i());
    }
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 130);
    let placed: Vec<(i32, f64, f64, f64, f32)> =
        run.records.iter().filter(|r| r.op == "mob").map(|r| (r.v(0).i(), r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).f())).collect();
    assert_eq!(placed.len(), 3);
    let mut second: Option<u64> = None;
    let mut total = 0usize;
    for k in 0..ticks {
        let t = k as i32 + 1;
        if t == 1 {
            run.server.world.day_time = 15000;
        }
        if t == 40 {
            let i = run.server.login_at("probe2", t);
            second = Some(run.server.net().players[i].eid);
        }
        for r in run.records.iter().filter(|r| matches!(r.op.as_str(), "wfill" | "wblock" | "cmob" | "ctnt" | "give") && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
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
                "wblock" => set_block_at(&mut run, t, r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i(), 2),
                "cmob" => {
                    let e = make(&mut run, r.v(1).i(), r.v(2).d(), r.v(3).d(), r.v(4).d(), 0.0);
                    assert!(run.server.add_entity_at(e, t));
                }
                _ => {
                    let mut tnt = PrimedTntEntity::new(r.v(1).d(), r.v(2).d(), r.v(3).d());
                    tnt.fuse = 20;
                    if r.v(4).i() == 1 {
                        tnt.igniter = Some(run.eid);
                    }
                    assert!(run.server.add_entity_at(Entity::PrimedTnt(tnt), t));
                }
            }
        }
        if t == 28 {
            for &(id, x, y, z, yaw) in &placed {
                let e = make(&mut run, id, x, y, z, yaw);
                assert!(run.server.add_entity_at(e, t));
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
    eprintln!("creepermobs: {total} packets in {ticks} ticks identical");
}
