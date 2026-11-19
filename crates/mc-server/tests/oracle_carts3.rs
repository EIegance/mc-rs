//! Differential test: a minecart put on the rail under the player (both push each other), a pig beside it, a cart on a raised
//! line knocked off its end by a sprinting sword hit, a cart broken by the sword (oracle/golden/worldcarts3.golden,
//! ScenarioCarts3). The packets of both connections and every entity's state match the original's.

mod common;
use common::*;

#[test]
fn carts3_matches_oracle() {
    let mut run = start("worldcarts3.golden");
    run.server.world.spawn_animals = true;
    // the probe turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 200);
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
            // the stage the probe built and the minecarts in the hotbar
            for r in run.records.iter().filter(|r| r.op == "fill" || r.op == "put" || r.op == "give").cloned().collect::<Vec<_>>() {
                match r.op.as_str() {
                    "fill" => {
                        for x in r.v(0).i()..=r.v(3).i() {
                            for y in r.v(1).i()..=r.v(4).i() {
                                for z in r.v(2).i()..=r.v(5).i() {
                                    set_block_at(&mut run, t, x, y, z, r.v(6).i(), 0, 2);
                                }
                            }
                        }
                    }
                    "put" => set_block_at(&mut run, t, r.v(0).i(), r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i()),
                    _ => {
                        let eid = run.eid;
                        if let Some(mc_core::entity::Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                            p.inventory.items[r.v(0).i() as usize] = Some(mc_core::item::ItemStack::new(r.v(1).i(), r.v(2).i(), 0));
                        }
                    }
                }
            }
        }
        if t == 2 {
            // the pig let loose beside the cart (not initialized)
            let mobs: Vec<(i32, f64, f64, f64, f32)> =
                run.records.iter().filter(|r| r.op == "mob").map(|r| (r.v(0).i(), r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).f())).collect();
            for (id, x, y, z, yaw) in mobs {
                assert_eq!(id, 90);
                let mut m = run.server.world.new_animal(mc_core::entity::MobKind::Pig, x, y, z);
                mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
                assert!(run.server.add_entity_at(mc_core::entity::Entity::PathMob(Box::new(m)), t));
            }
        }
        set_identities(&mut run, k);
        run.server.tick();
        compare_estates(&run.records, &mut run.server.world, t);
        compare(&mut run, t, &[]);
        check_world(&mut run, k);
        if let Some((_, eid)) = second {
            let net = run.server.net();
            let sent2 = net.players.iter().chain(net.departed.iter()).find(|p| p.eid == eid).expect("the second player").sent.clone();
            compare_sent(&run.records, &sent2, t, "sent2", &[]);
        }
        total += want_for(&run.records, t).len() + want_for_tag(&run.records, t, "sent2").len();
    }
    eprintln!("carts3: {total} packets in {ticks} ticks identical");
}
