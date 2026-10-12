//! Differential test (D135 part I): a player right-clicks with each block item the port now places (the plain blocks,
//! the subtype items with two damages each, the soil-checked plants, carpets, a tall grass replaced, an occupied cell
//! refused, a wall's side face, and the liquids last), one placement every two ticks; a second player (joined at 40)
//! watches. The block changes, sounds, and every entity's state match the original's (oracle/golden/worldplaceblocks
//! .golden, ScenarioPlaceblocks). The stage is set at tick 2 (`fill` and `put`); each held stack at its tick (`held`).

mod common;
use common::*;

#[test]
fn placeblocks_match_oracle() {
    let mut run = start("worldplaceblocks.golden");
    run.server.world.spawn_animals = true;
    // the probe turns the gamerule doMobSpawning off before the first tick
    run.server.world.do_mob_spawning = false;
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 300);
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
            // the stage the probe built (flags 2: no neighbour updates)
            for r in run.records.iter().filter(|r| r.op == "fill" || r.op == "put").cloned().collect::<Vec<_>>() {
                let w = &mut run.server.world;
                if r.op == "fill" {
                    for x in r.v(0).i()..=r.v(3).i() {
                        for y in r.v(1).i()..=r.v(4).i() {
                            for z in r.v(2).i()..=r.v(5).i() {
                                w.set_block_with_metadata(x, y, z, r.v(6).i(), 0, 2);
                            }
                        }
                    }
                } else {
                    w.set_block_with_metadata(r.v(0).i(), r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), 2);
                }
            }
        }
        // the stack in the selected slot (0) for this tick's right-click
        for r in run.records.iter().filter(|r| r.op == "held" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let eid = run.eid;
            if let Some(mc_core::entity::Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                p.inventory.items[0] = Some(mc_core::item::ItemStack::new(r.v(1).i(), r.v(2).i(), r.v(3).i()));
            }
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        compare_estates(&run.records, &run.server.world, t);
        compare(&mut run, t, &[]);
        if let Some((_, eid)) = second {
            let net = run.server.net();
            let sent2 = net.players.iter().chain(net.departed.iter()).find(|p| p.eid == eid).expect("the second player").sent.clone();
            compare_sent(&run.records, &sent2, t, "sent2", &[]);
        }
        total += want_for(&run.records, t).len() + want_for_tag(&run.records, t, "sent2").len();
    }
    eprintln!("placeblocks: {total} packets in 300 ticks identical");
}
