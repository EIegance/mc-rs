//! Differential test: a player right-clicks note blocks (over stone, planks, glass; one covered), a repeater (all four
//! delays, driven by a lever), two comparators (a cauldron's level; a redstone block at the second's side), a cake
//! (hungry, full, hungry again, to the last slice), flower pots (saplings, an empty hand, a stone), a jukebox (records
//! in, ejected as item entities) and a dragon egg (teleports; then falls or lands); a second player (joined at 40)
//! watches. The block updates, block events, sounds, 1005 events and every entity's state match the original's
//! (oracle/golden/worldblocks2.golden, ScenarioBlocks2).

mod common;
use common::*;

#[test]
fn blocks2_match_oracle() {
    let mut run = start("worldblocks2.golden");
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
            // the stage the probe built (flags 2: no neighbour updates), and the stone in hotbar slot 1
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
            let eid = run.eid;
            if let Some(mc_core::entity::Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                p.inventory.items[0] = Some(mc_core::item::ItemStack::new(6, 2, 1));
                p.inventory.items[1] = Some(mc_core::item::ItemStack::new(2256, 1, 0));
                p.inventory.items[3] = Some(mc_core::item::ItemStack::new(2257, 1, 0));
                p.inventory.items[4] = Some(mc_core::item::ItemStack::new(1, 3, 0));
                p.food_level = 12;
            }
        }
        if t == 130 {
            let eid = run.eid;
            if let Some(mc_core::entity::Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                p.food_level = 0;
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
    eprintln!("blocks2: {total} packets in 200 ticks identical");
}
