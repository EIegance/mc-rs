//! Differential test: minecarts on a straight track - a powered-rail run into a standing cart, a detector rail with a
//! lamp, an activator rail, the end of the rails - and a chest minecart hit while sprinting and punched until it breaks,
//! its contents scattering (oracle/golden/worldcarts2.golden, ScenarioCarts2). The packets of both connections and every
//! entity's state match the original's.

mod common;
use common::*;

#[test]
fn carts2_matches_oracle() {
    let mut run = start("worldcarts2.golden");
    run.server.world.spawn_animals = true;
    // the probe turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 260);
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
        if t == 12 {
            // the chest cart's contents, put in by the probe
            let items: Vec<(usize, i32, i32)> = run.records.iter().filter(|r| r.op == "cartitem").map(|r| (r.v(0).i() as usize, r.v(1).i(), r.v(2).i())).collect();
            for e in run.server.world.entity_map.values_mut() {
                if let mc_core::entity::Entity::Minecart(m) = e {
                    if m.variant == 1 {
                        for &(slot, id, n) in &items {
                            m.items[slot] = Some(mc_core::item::ItemStack::new(id, n, 0));
                        }
                    }
                }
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
    eprintln!("carts2: {total} packets in {ticks} ticks identical");
}
