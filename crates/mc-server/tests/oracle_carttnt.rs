//! Differential test (D22x): TNT minecart items placed on rails, one on a powered activator rail (primed: entity event 10, the
//! fuse sound), saved with the chunk and read back during the fuse, going off with the rails and their bed spared, the second
//! (named) one blown up by it, dropping its named minecart item and going off unprimed (oracle/golden/worldcarttnt.golden,
//! ScenarioCarttnt). The saved chunks match byte for byte; the packets of both connections and every entity's state match the
//! original's.

#[allow(dead_code)]
mod common;
#[path = "common/cartsave.rs"]
mod cartsave;
mod stage;

#[test]
fn carttnt_matches_oracle() {
    let records = mc_golden::load("worldcarttnt.golden");
    let saved: Vec<_> = records.iter().filter(|r| r.op == "cartchunk").cloned().collect();
    assert!(!saved.is_empty());
    let mut compared = 0;
    stage::run_stage("worldcarttnt.golden", 150, "carttnt", |run, t| cartsave::check(&saved, &run.server.world, t, &mut compared));
    assert_eq!(compared, saved.len());
}
