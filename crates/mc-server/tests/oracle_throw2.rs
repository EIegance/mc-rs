//! Differential test (D141 gaps, part 2): throwing in creative mode (a snowball at the ground, not used up; an ender
//! pearl, which does nothing; a snowball again), then in survival: snowballs at the second player (joined at 40; its
//! spawn protection is over by 100), which take it at damage 0. Every packet of both connections and every entity's
//! state match the original's (oracle/golden/worldthrow2.golden, oracle ScenarioThrow2).

mod common;
use common::*;
use mc_core::entity::Entity;

#[test]
fn throw2_match_oracle() {
    let mut run = start("worldthrow2.golden");
    // the scenario turns the gamerule doMobSpawning off before the first tick and pins Item.random
    run.server.world.do_mob_spawning = false;
    let seed = run.records.iter().find(|r| r.op == "itemrandom").expect("the pinned seed").v(0).l();
    run.server.world.item_random = Some(mc_jvm::JavaRandom::new(seed));
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 130);
    // the stacks the scenario puts in the hotbar before a tick: (tick, slot, item, count)
    let gives: Vec<(i32, usize, i32, i32)> =
        run.records.iter().filter(|r| r.op == "given").map(|r| (r.v(0).i(), r.v(1).i() as usize, r.v(2).i(), r.v(3).i())).collect();
    assert_eq!(gives.len(), 3);
    // the creative flag the scenario sets before a tick: (tick, on)
    let creative: Vec<(i32, bool)> = run.records.iter().filter(|r| r.op == "creative").map(|r| (r.v(0).i(), r.v(1).i() == 1)).collect();
    assert_eq!(creative.len(), 2);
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
        // the block sets of the scenario before this tick (flags 2), in record order, through the between-tick path
        for r in run.records.iter().filter(|r| r.op == "put" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            set_block_at(&mut run, t, r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i(), 2);
        }
        // what the scenario sets on the player before a tick (the server's state; the packets are queued above)
        let eid = run.eid;
        for &(gt, slot, item, count) in &gives {
            if gt == t {
                if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                    p.inventory.items[slot] = Some(mc_core::item::ItemStack::new(item, count, 0));
                }
            }
        }
        for &(ct, on) in &creative {
            if ct == t {
                if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                    p.abilities.creative_mode = on;
                }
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
    eprintln!("throw2: {total} packets in 130 ticks identical; {} projectile entity hits", run.server.world.projectile_entity_hits);
}
