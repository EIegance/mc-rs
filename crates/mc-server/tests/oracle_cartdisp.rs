//! Differential test (D22x): dispensers holding furnace, TNT (named), hopper and chest (named) minecart items put the carts on a
//! row of rails (one on the rail below the air in front of a raised dispenser; one facing a wall drops the item), the carts are
//! saved with their chunks and read back (oracle/golden/worldcartdisp.golden, ScenarioCartdisp). The saved chunks match byte
//! for byte; the packets of both connections and every entity's state match the original's.

#[allow(dead_code)]
mod common;
#[path = "common/cartsave.rs"]
mod cartsave;
mod stage;

#[test]
fn cartdisp_matches_oracle() {
    let records = mc_golden::load("worldcartdisp.golden");
    let saved: Vec<_> = records.iter().filter(|r| r.op == "cartchunk").cloned().collect();
    assert!(!saved.is_empty());
    let mut compared = 0;
    stage::run_stage("worldcartdisp.golden", 80, "cartdisp", |run, t| cartsave::check(&saved, &run.server.world, t, &mut compared));
    assert_eq!(compared, saved.len());
}
