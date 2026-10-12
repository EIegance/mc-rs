//! Differential test: the player takes 100 void damage between ticks 49 and 50 (the damage-taken stat, the hurt status,
//! the death sound to the others, the death message, every stack dropped, the deaths stat) and asks to respawn at 70 (a
//! new player entity at the spawn point), watched by a second player (joined at 40); both connections match the
//! original's (oracle/golden/worlddeath.golden, PlayerProbe "death").

mod common;
use common::*;

#[test]
fn death_matches_oracle() {
    let mut run = start("worlddeath.golden");
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 120);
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
                p.inventory.items[0] = Some(mc_core::item::ItemStack::new(17, 3, 0));
                p.inventory.items[3] = Some(mc_core::item::ItemStack::new(3, 5, 0));
                p.inventory.armor[3] = Some(mc_core::item::ItemStack::new(298, 1, 0));
            }
        }
        if t == 50 {
            let idx = run.idx;
            assert!(run.server.damage_player_at(idx, 50, mc_core::world::mining::PlayerDamage::OutOfWorld, 100.0), "the damage is taken");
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
    eprintln!("death: {total} packets in 100 ticks identical");
}
