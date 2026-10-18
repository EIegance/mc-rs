//! Differential test (S3): every container block with hoppers, droppers, a dispenser, comparators and the player (oracle/golden/
//! worldcontainers.golden, ScenarioContainers): brewing stands (`SidedInventory` slots per side: the ingredient slot from above,
//! the potion slots from the sides and below), a beacon between two hoppers, trapped chests, a furnace, jukeboxes (twelve discs
//! put in and taken out by the player, read by comparators), droppers facing every kind of block, and all of them broken with
//! their contents. The saved chunks (block entities included) match byte for byte; the packets of both connections and every
//! entity's state match the original's.

#[allow(dead_code)]
mod common;
#[path = "common/cartsave.rs"]
mod cartsave;
mod stage;

#[test]
fn containers_match_oracle() {
    let records = mc_golden::load("worldcontainers.golden");
    let saved: Vec<_> = records.iter().filter(|r| r.op == "cartchunk").cloned().collect();
    assert!(!saved.is_empty());
    let mut compared = 0;
    stage::run_stage("worldcontainers.golden", 190, "containers", |run, t| cartsave::check(&saved, &run.server.world, t, &mut compared));
    assert_eq!(compared, saved.len());
}
