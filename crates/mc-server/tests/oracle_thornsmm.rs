//! Differential test (D203): thorns on a mob that another mob hits (oracle/golden/worldthornsmm.golden, ScenarioThornsmm). Zombies in
//! stone pens hit villagers in thorns armour: each blow that hurts rolls `ThornsEnchantment.applyDamageWildcard` on the zombie's
//! Random, hurts the zombie (with the sound; thorns XXXI kills it) and wears the first piece with thorns (a leather helmet one point
//! from breaking breaks; unbreaking draws the villager's Random). The packets of both connections and every entity's state match
//! the original's.

mod common;
mod stage;

#[test]
fn thornsmm_matches_oracle() {
    stage::run_stage("worldthornsmm.golden", 360, "thornsmm", |_run, _t| {});
}
