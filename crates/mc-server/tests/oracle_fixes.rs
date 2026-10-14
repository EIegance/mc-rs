//! Differential test (D208): paths that used to say "not ported" (oracle/golden/worldfixes.golden, ScenarioFixes). A pig on a
//! raised line of rails climbs into a minecart a sprinting hit sends along it (a mob boards a moving rideable cart); the cart
//! leaves the end of the line and falls into a pit, and the pig rider takes the fall (the cart's `takeFallDamage` goes to its
//! rider). A burning primed TNT in a pool of water is put out with a fizz from its own Random. Every packet of both connections
//! and every entity's state match the original's.

mod common;
mod stage;

#[test]
fn fixes_matches_oracle() {
    stage::run_stage("worldfixes.golden", 180, "fixes", |_run, _t| {});
}
