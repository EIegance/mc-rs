//! Differential test (D230): hopper minecarts placed on rails pull items from a chest above them, pick up item entities, are
//! disabled by a powered activator rail, are filled by a hopper block above them (an inventory entity found by
//! `getInventoryAt`), are saved with their chunks, read back and broken by sword hits (oracle/golden/worldcarthop.golden,
//! ScenarioCarthop). The saved chunks match byte for byte; the packets of both connections and every entity's state match the
//! original's.

#[allow(dead_code)]
mod common;
#[path = "common/cartsave.rs"]
mod cartsave;
mod stage;

#[test]
fn carthop_matches_oracle() {
    let records = mc_golden::load("worldcarthop.golden");
    let saved: Vec<_> = records.iter().filter(|r| r.op == "cartchunk").cloned().collect();
    assert!(!saved.is_empty());
    let mut compared = 0;
    stage::run_stage("worldcarthop.golden", 130, "carthop", |run, t| cartsave::check(&saved, &run.server.world, t, &mut compared));
    assert_eq!(compared, saved.len());
}
