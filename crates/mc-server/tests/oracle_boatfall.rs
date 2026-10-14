//! Differential test (D201): a ridden boat that lands after a fall passes the fall to its rider (oracle/golden/worldboatfall.golden,
//! ScenarioBoatfall). `Entity.checkFallDamage` -> `takeFallDamage` -> `rider.takeFallDamage`: zombies, a pig and a creeper (one fall
//! is deadly, one ends in water) and a survival player. A boat of 1.6.4 has no fall of its own (it does not break). The drops of the
//! dead zombie appear inside the boat's box, which `World.getBlockCollisions` (`pushAwayFrom`) must not see. The packets of both
//! connections and every entity's state match the original's.

mod common;
mod stage;

#[test]
fn boatfall_matches_oracle() {
    stage::run_stage("worldboatfall.golden", 100, "boatfall", |_, _| {});
}
