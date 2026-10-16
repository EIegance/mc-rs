//! Differential test: the ender dragon's parts in water. The parts are plain entities the dragon ticks (`Entity.baseTick`):
//! `checkWaterCollisions` pushes a part in water by the flow (its own velocity), a part that enters water after its first tick splashes
//! (a sound whose volume comes from that velocity, the pitch from the part's own Random) and a burning part is put out; the head and
//! the body destroy the water in their boxes, which flows back (oracle/golden/worlddragonwater.golden, ScenarioDragonwater). Every
//! packet, the player's state and the entities, the dragon's fields and the Randoms of both worlds match the original's.

mod common;
use common::end::run_end;

#[test]
fn dragonwater_matches_oracle() {
    let total = run_end("worlddragonwater.golden", 200, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("dragonwater: {total} packets in 200 ticks identical");
}
