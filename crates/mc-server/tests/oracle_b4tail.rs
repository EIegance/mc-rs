//! Differential test (B4c): the rest of the tick of non-living entities that touch an end portal block in the Nether (`b4tail`:
//! ScenarioB4tail): `changeDimension(1)` returns into the middle of `Entity.move` with the End as the entity's world, so the rest of the
//! move and of the tick (a rocket's launch sound, a primed TNT's explosion, a falling block's landing, ...) is the End's. Every packet, the
//! players' states, the entities and Randoms of all three worlds match the original's (oracle/golden/worldb4tail.golden).

mod common;
use common::dims::run_dims;

#[test]
fn b4tail_matches_oracle() {
    let seen = run_dims("worldb4tail.golden", 120, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("b4tail: {seen:?}");
    assert!(seen.hops >= 1, "the player changed dimension {} times", seen.hops);
    eprintln!("b4tail: {} packets in 120 ticks identical", seen.packets);
}
