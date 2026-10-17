//! Differential test (Q1b): the combat paths that used to panic (oracle/golden/worldcombatpanics.golden, ScenarioCombatpanics).
//! On hard difficulty the first player's thorns armour hurts zombies (a leader zombie calls reinforcements), zombie pigmen
//! (a player's thorns anger the pigmen around) and a skeleton with a Fire Aspect / Knockback sword (the player is thrown back
//! and set alight); in sealed cells a zombie with such a sword hits a villager and a zombie hits a villager in thorns armour;
//! two players fight beside their tamed wolves (`WolfEntity.shouldAttack` for a player target and for another player's wolf).

mod common;
mod mob_run;
use mob_run::Opts;

#[test]
fn combatpanics_matches_oracle() {
    mob_run::run("worldcombatpanics.golden", Opts { ticks: 720, ..Default::default() });
}
