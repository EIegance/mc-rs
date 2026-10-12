//! Differential test: the menus of a dispenser, a dropper and a hopper (over a chest). Arrows go in by a shift-click,
//! cobblestone by hand, every click kind (right-click, swap, hotbar swap, drop) follows; an iron ingot goes in and out
//! of the dropper; the hopper is given a stack and a sword and passes items down to its chest; a stack on the cursor is
//! dropped when the dropper's menu closes; the dropper is removed under its open menu (the server closes it); a second
//! player (joined at 40) watches. Both connections and every entity's state match the original's
//! (oracle/golden/worlddispensers2.golden, ScenarioDispensers2).

mod common;
use common::*;

#[test]
fn dispensers2_match_oracle() {
    let mut run = start("worlddispensers2.golden");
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
            // the stage the probe built (flags 2: no neighbour updates), and what the player carries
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
                use mc_core::item::ItemStack;
                p.inventory.items[0] = Some(ItemStack::new(262, 10, 0));
                p.inventory.items[1] = Some(ItemStack::new(4, 20, 0));
                p.inventory.items[2] = Some(ItemStack::new(265, 1, 0));
                p.inventory.items[3] = Some(ItemStack::new(4, 40, 0));
                p.inventory.items[4] = Some(ItemStack::new(280, 64, 0));
                p.inventory.items[5] = Some(ItemStack::new(276, 1, 0));
            }
        }
        for r in run.records.iter().filter(|r| r.op == "gone" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            // the dropper goes away under the open menu (World.setBlock: id 0, flags 3)
            run.server.world.set_block_with_metadata(r.v(1).i(), r.v(2).i(), r.v(3).i(), 0, 0, 3);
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
    eprintln!("dispensers2: {total} packets in 200 ticks identical");
}
