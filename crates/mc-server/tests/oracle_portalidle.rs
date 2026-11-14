//! Differential test (parity-read-tick-order rows 1 and 2): an item that goes through a portal (`portalidle`: ScenarioPortalidle). The player
//! stands in the Nether, the overworld has had nobody in it for more than 1200 ticks (`ServerWorld.tickEntities` returns before its entities,
//! see `idle_timeout`); an item at rest in a Nether portal block changes dimension, and `Entity.changeDimension` resets both worlds' idle
//! counters (`resetIdleTimeout`), so the copy in the overworld falls and ages. Four falling sand blocks land on torches in the ticks around it:
//! each drops an item (a new entity, taken after the portal copy: the copy's network id and Random are made at the touch, in the middle of
//! the Nether's entity loop). The entities of both worlds, the additions to the Nether, the Math.random() stream and Randoms made, and every
//! packet the player is sent match the original's (oracle/golden/worldportalidle.golden).

mod common;
use common::nether::run_nether;

#[test]
fn portalidle_matches_oracle() {
    let mut idle_seen = 0;
    let mut reset_seen = false;
    let (total, in_nether) = run_nether("worldportalidle.golden", 1500, &["*"], &mut |run, t| {
        let idle = run.server.world.idle_timeout;
        // (the overworld has had nobody in it since the arrival, about tick 100: frozen from about tick 1300 to the item's change of dimension)
        if t == 1350 {
            idle_seen = idle;
        }
        if t == 1400 && idle < 1200 {
            reset_seen = true;
        }
    });
    eprintln!("portalidle: {total} packets in 1500 ticks identical ({in_nether} ticks in the Nether), overworld idle counter at 1350: {idle_seen}");
    assert!(idle_seen >= 1200, "the overworld was idle before the item went through ({idle_seen})");
    assert!(reset_seen, "the item's change of dimension reset the overworld's idle counter");
}
