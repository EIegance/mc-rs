//! Differential test: a player shears two sheep (one twice: nothing the second time), milks a cow twice (the second
//! bucket turns into the milk bucket in its slot, the first goes to a free slot) and saddles a pig; the wool with its
//! velocity pushed after the pin, the shears' wear, the slot changes, the metadata of the sheep and the pig, the sounds,
//! and the player picking the wool up, with a move packet every tick, watched by a second player (joined at 40); both
//! connections and every entity's state match the original's (oracle/golden/worldshear.golden, PlayerProbe "shear").

mod common;
use common::*;
use mc_core::entity::{Entity, MobKind};

#[test]
fn shear_matches_oracle() {
    let mut run = start("worldshear.golden");
    run.server.world.spawn_animals = true;
    // the probe turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 200);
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
                    90 => MobKind::Pig,
                    91 => MobKind::Sheep,
                    92 => MobKind::Cow,
                    _ => unreachable!(),
                };
                let w = &mut run.server.world;
                let mut m = w.new_animal(kind, x, y, z);
                mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
                assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t));
            }
        }
        if t == 2 {
            // shears, two buckets and a saddle in the hotbar, as the probe gives them
            let eid = run.eid;
            if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                p.inventory.items[0] = Some(mc_core::item::ItemStack::new(359, 1, 0));
                p.inventory.items[1] = Some(mc_core::item::ItemStack::new(325, 2, 0));
                p.inventory.items[2] = Some(mc_core::item::ItemStack::new(329, 1, 0));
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
    eprintln!("shear: {total} packets in 200 ticks identical");
}
