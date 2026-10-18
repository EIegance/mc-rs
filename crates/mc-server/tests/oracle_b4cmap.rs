//! Differential test (B4c): two players holding the same filled map in different dimensions (`b4cmap`: ScenarioB4cmap). The maps are the
//! dimensions' common storage (`mapStorage`) and a holder is the player object itself, so a player in the Nether stays a holder of a map that
//! the overworld's player ticks (and the other way round), and both are sent the updates. Every packet of both connections, the players'
//! states, the entities and Randoms of all three worlds match the original's (oracle/golden/worldb4cmap.golden).

mod common;
use common::dims::run_dims;

#[test]
fn b4cmap_matches_oracle() {
    let mut map_packets = (0usize, 0usize);
    let seen = run_dims("worldb4cmap.golden", 160, &mut |_run, _t| {}, &mut |run, _t| {
        // the map packets (id 131) the first player was sent, and the other sessions
        let sent = &run.server.net().players[run.idx].sent;
        map_packets.0 = sent.iter().filter(|s| s.id == 131).count();
        map_packets.1 = run.server.net().players.iter().skip(1).map(|p| p.sent.iter().filter(|s| s.id == 131).count()).sum();
    });
    eprintln!("b4cmap: {seen:?}");
    assert!(seen.hops >= 2, "the first player changed dimension {} times", seen.hops);
    assert!(map_packets.0 >= 10 && map_packets.1 >= 10, "map packets: {map_packets:?}");
    eprintln!("b4cmap: {} packets in 160 ticks identical", seen.packets);
}
