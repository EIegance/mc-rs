//! Differential test (the piston-moved entities' `Entity.move` tail; oracle/golden/worldpistfire.golden, ScenarioPistfire): a piston moves a primed TNT
//! into fire, falling sand, an arrow and a firework rocket into a cactus, and burning TNT, sand, an item and an orb in the rain
//! (`MovingBlockEntity.moveEntities` -> `Entity.move`: the block collisions, the fire step, the fizz). The packets and every entity's state match the original's.

mod common;
mod stage;

#[test]
fn pistfire_matches_oracle() {
    stage::run_stage("worldpistfire.golden", 280, "pistfire", |_, _| {});
}
