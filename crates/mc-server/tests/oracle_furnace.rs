//! Differential test: a furnace - opened (the properties), ore shift-clicked into the input and coal clicked into the
//! fuel slot, two ingots smelted over 400 ticks and taken (a shift-click with the crafted stat and the iron achievement,
//! the experience roll; a click), closed - with a move packet every tick, watched by a second player (joined at 40);
//! both connections match the original's (oracle/golden/worldfurnace.golden, PlayerProbe "furnace").

mod common;
use common::*;

#[test]
fn furnace_matches_oracle() {
    let mut run = start("worldfurnace.golden");
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 480);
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
            // what PlayerProbe gives the player before tick 2
            let eid = run.eid;
            if let Some(mc_core::entity::Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                p.inventory.items[0] = Some(mc_core::item::ItemStack::new(15, 2, 0));
                p.inventory.items[1] = Some(mc_core::item::ItemStack::new(263, 2, 0));
            }
            let at = run.records.iter().find(|r| r.op == "furnaceat").expect("furnaceat").clone();
            run.server.world.set_block_with_metadata(at.v(0).i(), at.v(1).i(), at.v(2).i(), 61, 0, 3);
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        compare(&mut run, t, &[]);
        if let Some((_, eid)) = second {
            let net = run.server.net();
            let sent2 = net.players.iter().chain(net.departed.iter()).find(|p| p.eid == eid).expect("the second player").sent.clone();
            compare_sent(&run.records, &sent2, t, "sent2", &[]);
        }
        total += want_for(&run.records, t).len() + want_for_tag(&run.records, t, "sent2").len();
    }
    eprintln!("furnace: {total} packets in 100 ticks identical");
}

/// `Stats.ITEMS_CRAFTED` (recipe and smelting results after `mergeBlockStats`) is the original's for every item id.
#[test]
fn crafted_stats_match_oracle() {
    let records = mc_golden::load("recipes.golden");
    let r = records.iter().find(|r| r.op == "statcrafted").expect("statcrafted");
    let mut want = std::collections::HashMap::new();
    for k in 0..r.tokens.len() / 2 {
        want.insert(r.v(2 * k).i(), r.v(2 * k + 1).i());
    }
    for id in 0..32000 {
        assert_eq!(mc_server::menu_net::crafted_stat(id), want.get(&id).copied(), "Stats.ITEMS_CRAFTED[{id}]");
    }
}
