//! Differential test (B4): a player with a chest window open changes dimension
//! (`b4qmenu`: ScenarioB4qmenu). Every packet, the player's state, the entities and Randoms of all three worlds match the
//! original's (oracle/golden/worldb4qmenu.golden).

mod common;
use common::dims::run_dims;

#[test]
fn b4qmenu_matches_oracle() {
    let seen = run_dims("worldb4qmenu.golden", 120, &mut |_run, _t| {}, &mut |run, t| {
        // a debugging record: the chest's lid and viewer count in the overworld, port against the original (`lid i:tick f:progress f:last i:viewers`)
        let (x, y, z) = (267 + 2, 80, 200);
        let _ = (x, y, z);
        for r in run.records.clone().iter().filter(|r| r.op == "lid" && r.v(0).i() == t) {
            let have = run.server.with_net_in(0, |_n, w| {
                let b = w.get_block(269, 80, 200);
                let _ = b;
                match w.get_block_entity(269, 80, 200) {
                    Some(mc_core::block_entity::BlockEntity::Chest(c)) => Some((c.progress, c.last_progress, c.viewers)),
                    _ => None,
                }
            });
            eprintln!("tick {t}: lid port {have:?} golden ({}, {}, {})", r.v(1).f(), r.v(2).f(), r.v(3).i());
        }
    });
    eprintln!("b4qmenu: {seen:?}");
    assert!(seen.hops >= 2, "the player changed dimension {} times", seen.hops);
    eprintln!("b4qmenu: {} packets in 120 ticks identical", seen.packets);
}
