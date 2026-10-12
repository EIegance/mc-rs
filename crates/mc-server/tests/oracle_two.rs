//! Differential test: a second player logs in between ticks 39 and 40 and its connection is lost between ticks 119 and
//! 120; both connections' packet streams match the original's (oracle/golden/worldtwo.golden, PlayerProbe "two").

mod common;
use common::*;

#[test]
fn two_players_match_oracle() {
    let mut run = start("worldtwo.golden");
    compare(&mut run, 0, &[]);
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 200);
    let info = run.records.iter().find(|r| r.op == "playerinfo2").expect("playerinfo2").clone();
    let mut second = None;
    let mut total = 0usize;
    for k in 0..ticks {
        let t = k as i32 + 1;
        if t == 40 {
            assert_eq!(run.server.world.next_network_id, info.v(0).i(), "the second player's network id");
            let idx = run.server.login_at("probe2", t);
            assert_eq!(run.server.world.entity_randoms, info.v(4).i() as i64, "entity Randoms with the second player");
            let eid = run.server.net().players[idx].eid;
            match &run.server.world.entity_map[&eid] {
                mc_core::entity::Entity::Player(p) => {
                    assert_eq!(p.base.x.to_bits(), info.v(1).d_bits(), "x");
                    assert_eq!(p.base.y.to_bits(), info.v(2).d_bits(), "y");
                    assert_eq!(p.base.z.to_bits(), info.v(3).d_bits(), "z");
                }
                _ => unreachable!(),
            }
            second = Some(idx);
        }
        if t == 120 {
            run.server.lost_connection(second.unwrap(), t);
        }
        set_identities(&mut run, k);
        run.server.tick();
        check_world(&mut run, k);
        compare(&mut run, t, &[]);
        if let Some(i) = second {
            let sent2 = if t < 120 { run.server.net().players[i].sent.clone() } else { run.server.net().departed[0].sent.clone() };
            compare_sent(&run.records, &sent2, t, "sent2", &[]);
        }
        total += want_for(&run.records, t).len() + want_for_tag(&run.records, t, "sent2").len();
    }
    eprintln!("two players: {total} packets in 200 ticks identical");
}
