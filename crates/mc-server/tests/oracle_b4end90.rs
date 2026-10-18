//! Differential test (B4): a nether portal block (90) in the End (`b4end90`: ScenarioB4end90). The journey into the End, then a lone
//! portal block in the player's cell: the base tick's `changeDimension(-1)` from the End into the Nether (the Nether's `PortalForcer`
//! with the End's coordinates divided by 8), the walk into the forcer's portal to the overworld (times eight) and on, hopping.
//! Every packet, the player's state, the entities and Randoms of all three worlds match the original's
//! (oracle/golden/worldb4end90.golden).

mod common;
use common::dims::run_dims;

#[test]
fn b4end90_matches_oracle() {
    let seen = run_dims("worldb4end90.golden", 400, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("b4end90: {seen:?}");
    // the End's nether portal block takes the player to the Nether - and no further: `PlayerManager.changeDimension(entity, 1, ..)` is
    // given the OLD dimension and skips the placing for 1 (no `addEntity`, no forcer): the player is in the Nether's chunk map but in
    // none of its entity lists, so nothing ticks it and the portal it never arrived at is never built
    assert_eq!(seen.hops, 2, "the player changed dimension {} times", seen.hops);
    assert!(seen.ticks_in[0] > 300 && seen.ticks_in[2] > 3 && seen.ticks_in[1] > 3, "{:?}", seen.ticks_in);
    assert!(seen.nether_log.is_empty(), "the Nether's PortalForcer ran: {:?}", seen.nether_log);
    eprintln!("b4end90: {} packets in 400 ticks identical", seen.packets);
}
