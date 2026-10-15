//! Differential test (D22x): furnace minecarts placed by the client's items, fuelled with coal and charcoal, pushed, burning out,
//! pushing a plain minecart, broken by sword hits (a named one drops a named minecart item), saved with their chunks and read
//! back (oracle/golden/worldcartfur.golden, ScenarioCartfur). The saved chunks match byte for byte; the packets of both
//! connections and every entity's state match the original's.

#[allow(dead_code)]
mod common;
#[path = "common/cartsave.rs"]
mod cartsave;
mod stage;

#[test]
fn cartfur_matches_oracle() {
    let records = mc_golden::load("worldcartfur.golden");
    let saved: Vec<_> = records.iter().filter(|r| r.op == "cartchunk").cloned().collect();
    assert!(!saved.is_empty());
    let mut compared = 0;
    stage::run_stage("worldcartfur.golden", 130, "cartfur", |run, t| cartsave::check(&saved, &run.server.world, t, &mut compared));
    assert_eq!(compared, saved.len());
}
