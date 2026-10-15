//! Differential test: experience orbs spawned near a player (between ticks 49 / 50 .. 69 / 70; one out of its reach)
//! fly to it and are picked up one at a time (`xpCooldown`): the orb sound, the pickup, the score and the experience
//! packets, the level gained; with a move packet every tick, watched by a second player (joined at 40); both
//! connections match the original's (oracle/golden/worldorbs.golden, PlayerProbe "orbs").

mod common;
use common::*;

#[test]
fn orbs_match_oracle() {
    let mut run = start("worldorbs.golden");
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 160);
    let orbs: Vec<(i32, f64, f64, f64, i32)> =
        run.records.iter().filter(|r| r.op == "orb").map(|r| (r.v(0).i(), r.v(1).d(), r.v(2).d(), r.v(3).d(), r.v(4).i())).collect();
    assert_eq!(orbs.len(), 8);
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
        for &(at, x, y, z, xp) in &orbs {
            if at == t {
                let seed = run.server.world.entity_randoms;
                let o = mc_core::entity::XpOrbEntity::new(x, y, z, xp, seed);
                assert!(run.server.add_entity_at(mc_core::entity::Entity::XpOrb(o), t));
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
    let eid = run.eid;
    match &run.server.world.entity_map[&eid] {
        mc_core::entity::Entity::Player(p) => assert_eq!((p.xp_level, p.xp, p.score), (5, 92, 92), "the experience taken"),
        _ => unreachable!(),
    }
    eprintln!("orbs: {total} packets in 160 ticks identical");
}
