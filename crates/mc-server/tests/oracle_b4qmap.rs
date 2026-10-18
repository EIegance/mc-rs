//! Differential test (B4): a player carrying a filled map changes dimension and uses an empty map in the Nether
//! (`b4qmap`: ScenarioB4qmap). Every packet, the player's state, the entities and Randoms of all three worlds match the
//! original's (oracle/golden/worldb4qmap.golden).

mod common;
use common::dims::run_dims;

#[test]
fn b4qmap_matches_oracle() {
    let mut map_packets = (0, 0);
    let seen = run_dims("worldb4qmap.golden", 200, &mut |_run, _t| {}, &mut |run, _t| {
        // the map packets (id 131) the player was sent, in all and from the arrival in the Nether on
        let sent = &run.server.net().players[run.idx].sent;
        map_packets.0 = sent.iter().filter(|s| s.id == 131).count();
    });
    eprintln!("b4qmap: {seen:?}");
    assert!(seen.hops >= 2, "the player changed dimension {} times", seen.hops);
    assert!(map_packets.0 >= 10, "map packets: {map_packets:?}");
    eprintln!("b4qmap: {} packets in 200 ticks identical", seen.packets);
}
