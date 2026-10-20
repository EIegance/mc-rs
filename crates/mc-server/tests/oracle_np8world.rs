//! Differential test (NP8, batch B6): tick-order edge cases of the overworld (oracle/golden/worldnp8world.golden, ScenarioNp8world).
//! A power 11.4 blast in clear air whose block set has a JDK 8 tree bin (the explosion packet lists the blocks in the set's iteration
//! order); a piston pushing the player and primed TNT into fire and a cactus (`takeFireDamage`, `CACTUS`, the fire timer); a comparator
//! broken by an arriving glass block and two comparators reading chests whose block entities are made from nothing, while the block
//! entities tick (`removeBlockEntity` / `setBlockEntity` on the pending list). The packets and every entity's state match the original's.

mod common;
mod stage;

#[test]
fn np8world_matches_oracle() {
    stage::run_stage("worldnp8world.golden", 250, "np8world", |_, _| {});
}
