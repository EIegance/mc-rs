//! Differential test (B4): two players and the portals (`b4mp`: ScenarioB4mp). Both invulnerable; one travels to the Nether, the other watches;
//! then the traveller comes back as the watcher leaves: two portal trips in the same tick in opposite directions; the watcher's
//! connection is lost right after its arrival (in transit, touching the portal) and it joins again in the Nether. Every packet of both
//! connections (and of the second session), the entities and Randoms of all three worlds match the original's
//! (oracle/golden/worldb4mp.golden).

mod common;
use common::dims::run_dims;

#[test]
fn b4mp_matches_oracle() {
    let seen = run_dims("worldb4mp.golden", 160, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("b4mp: {seen:?}");
    assert!(seen.hops >= 2, "the first player changed dimension {} times", seen.hops);
    // the first player leaves the Nether in the tick the second one leaves the overworld
    let back = seen.hop_log.iter().find(|h| h.1 == 0 && h.2 == 0).expect("p1 came back").0;
    let there = seen.hop_log.iter().find(|h| h.1 == 3 && h.2 == -1).expect("p3 went to the Nether").0;
    assert_eq!(back, there, "the two portal trips in opposite directions are in the same tick: {:?}", seen.hop_log);
    eprintln!("b4mp: {} packets in 160 ticks identical", seen.packets);
}
