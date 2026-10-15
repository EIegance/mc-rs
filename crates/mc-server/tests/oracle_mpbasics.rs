//! Differential test: multiplayer basics. A player drops one coal with Q (action 4), the whole stack with ctrl+Q (action 3),
//! and presses Q with an empty hand; hungry, it eats a mushroom stew to the end (the bowl comes back into the slot) and
//! drops the bowl with Q. As a non-operator it chats: an unknown command, /kill (refused), /me, /tell to the second
//! player, /help, /tell with too few arguments and to a player that is not there, /me with no text. The second player
//! (joined at 40) gets the drops, the messages and the item entities; every packet of both connections and every
//! entity's state match the original's (oracle/golden/worldmpbasics.golden, oracle ScenarioMpbasics).

mod common;
use common::*;

#[test]
fn mpbasics_matches_oracle() {
    let mut run = start("worldmpbasics.golden");
    run.server.world.spawn_animals = true;
    // the scenario turns the gamerule doMobSpawning off before the first tick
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
        // what the scenario gives the player before a tick: the coal at 2, the stew (hungry: food 10) at 9
        let eid = run.eid;
        if t == 2 || t == 9 {
            if let Some(mc_core::entity::Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                if t == 2 {
                    p.inventory.items[0] = Some(mc_core::item::ItemStack::new(263, 3, 0));
                } else {
                    p.food_level = 10;
                    p.inventory.items[0] = Some(mc_core::item::ItemStack::new(282, 1, 0));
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
    eprintln!("mpbasics: {total} packets in 200 ticks identical");
}
