//! Differential test (parity, user playtest 2026-10-30): hoppers feed furnaces from every side (oracle/golden/worldfurnhop.golden,
//! ScenarioFurnhop): west, east, north, south (fuel into slot 1 only, ore and other items refused), above (the input slot), below (a
//! hopper facing up: the bottom slots, fuel only) and a stocked furnace (merging). The saved chunks (block entities included) match
//! byte for byte; the packets of the connection and every entity's state match the original's.

#[allow(dead_code)]
mod common;
#[path = "common/cartsave.rs"]
mod cartsave;
mod stage;

#[test]
fn furnhop_matches_oracle() {
    let records = mc_golden::load("worldfurnhop.golden");
    let saved: Vec<_> = records.iter().filter(|r| r.op == "cartchunk").cloned().collect();
    assert!(!saved.is_empty());
    let mut compared = 0;
    stage::run_stage("worldfurnhop.golden", 80, "furnhop", |run, t| cartsave::check(&saved, &run.server.world, t, &mut compared));
    assert_eq!(compared, saved.len());
}
